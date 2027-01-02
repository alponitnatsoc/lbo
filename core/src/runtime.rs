//! Provider diagnostics: only the CLI's own authentication status, never a model or credential files.

use std::ffi::OsStr;
use std::time::Duration;

use serde_json::Value;

use crate::process::{self, Within};
use crate::sys;

/// What a provider says about its sign-in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Auth {
    Subscription,
    ManagedSubscription,
    ApiKey,
    Gateway,
    AuthenticatedUnknown,
    Missing,
    LoggedOut,
    ProbeFailed,
}

/// Variables that make a CLI work on something other than the subscription it is signed in to, whatever it says of itself:
/// `claude -p` always uses a key that is set, and `codex exec` takes CODEX_API_KEY.
pub const OTHER_ACCOUNTS: [&str; 7] = [
    "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN",
];

/// Those of them that are set here.
pub fn other_accounts() -> Vec<&'static str> {
    OTHER_ACCOUNTS.into_iter().filter(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty())).collect()
}

/// Runs a provider CLI with a deadline, in a process group of its own (`runtime_probe`, `runtime_within`). The CLI, and
/// any daemon it starts, must not retain the loop or refresh lock, which the shell holds on descriptors 8 and 9.
pub fn probe(program: impl AsRef<OsStr>, args: &[&str], without: &[&str], limit: Duration, with_errors: bool) -> Within {
    for descriptor in [8, 9] {
        let _ = sys::close_on_exec(descriptor); // an error means that it is not open
    }
    let mut command = process::command(program);
    command.args(args).env("LC_ALL", "C");
    for name in without {
        command.env_remove(name);
    }
    process::output_within(&mut command, limit, with_errors)
}

/// `runtime_status`, as a CLI says it without these variables. The CLI's output can contain account identifiers and partial keys: it is never shown.
pub fn status(runtime: &str, without: &[&str]) -> Auth {
    if !matches!(runtime, "claude" | "codex") {
        return Auth::ProbeFailed;
    }
    if process::which(runtime).is_none() {
        return Auth::Missing;
    }
    let limit = Duration::from_secs(8);
    if runtime == "claude" {
        let answer = probe("claude", &["auth", "status"], without, limit, false);
        return claude(&String::from_utf8_lossy(&answer.output), answer.code);
    }
    // `codex login status` prints to stderr in current releases.
    let answer = probe("codex", &["login", "status"], without, limit, true);
    codex(&String::from_utf8_lossy(&answer.output), answer.code)
}

fn claude(output: &str, code: i32) -> Auth {
    let Ok(Value::Object(said)) = serde_json::from_str::<Value>(output) else { return Auth::ProbeFailed };
    let logged_in = said.get("loggedIn").and_then(Value::as_bool);
    let text = |name: &str| said.get(name).and_then(Value::as_str);
    let method = text("authMethod");
    let out = logged_in == Some(false) || method == Some("none");
    if code == 1 && out && logged_in != Some(true) {
        return Auth::LoggedOut;
    }
    if code != 0 || out {
        return Auth::ProbeFailed;
    }
    match method {
        Some("third_party") => Auth::Gateway,
        Some("api_key" | "api_key_helper") => Auth::ApiKey,
        _ if text("apiKeySource") == Some("/login managed key") => Auth::ApiKey,
        Some("claude.ai" | "oauth_token") => match text("subscriptionType") {
            Some("team" | "enterprise") => Auth::ManagedSubscription,
            Some("pro" | "max" | "ultra") => Auth::Subscription,
            _ => Auth::AuthenticatedUnknown,
        },
        _ if logged_in == Some(true) => Auth::AuthenticatedUnknown,
        _ => Auth::ProbeFailed,
    }
}

/// An error and a signed-out result can have the same exit code, so the signed-out line is recognized explicitly.
fn codex(output: &str, code: i32) -> Auth {
    let output = format!("\n{}\n", output.trim_end_matches('\n'));
    let has = |lines: &[&str]| lines.iter().any(|line| output.contains(line));
    match code {
        0 if has(&["\nLogged in using ChatGPT\n"]) => Auth::Subscription,
        0 if has(&["\nAPI key configured", "\nLogged in using an API key", "\nLogged in using API key"]) => Auth::ApiKey,
        0 if has(&[
            "\nLogged in using workload identity\n",
            "\nLogged in using Amazon Bedrock ",
            "\nLogged in using access token\n",
            "\nLogged in using personal access token\n",
        ]) => Auth::Gateway,
        0 => Auth::AuthenticatedUnknown,
        1 if has(&["\nNot logged in\n"]) => Auth::LoggedOut,
        _ => Auth::ProbeFailed,
    }
}

/// `runtime_ready`: may a session start? `policy` "allow-alternative" accepts API-key and gateway sign-ins.
pub fn ready(auth: Auth, policy: &str) -> bool {
    match auth {
        Auth::Subscription | Auth::ManagedSubscription | Auth::AuthenticatedUnknown => true,
        Auth::ApiKey | Auth::Gateway => policy == "allow-alternative",
        _ => false,
    }
}

/// `runtime_description`: what follows the runtime's name in a line.
pub fn description(auth: Auth, runtime: &str) -> &'static str {
    match auth {
        Auth::Subscription => match runtime {
            "codex" => "is signed in with ChatGPT (workspace and plan unverified)",
            "claude" => "reports a personal Claude subscription",
            _ => "reports a subscription sign-in",
        },
        Auth::ManagedSubscription => "signed in with a Team or Enterprise subscription",
        Auth::ApiKey => "is configured for API-key access",
        Auth::Gateway => "reports gateway, cloud-provider, or access-token authentication",
        Auth::AuthenticatedUnknown => "reports authentication without a recognized subscription or billing mode",
        Auth::Missing => "is not installed or is missing from PATH",
        Auth::LoggedOut => "is not logged in",
        Auth::ProbeFailed => "could not confirm authentication (status check failed)",
    }
}

/// `runtime_guidance`: the line that says what to do, if anything is to be done.
pub fn guidance(runtime: &str, auth: Auth) -> Option<String> {
    let (login, check, url, account) = match runtime {
        "claude" => ("claude auth login", "claude auth status", "https://code.claude.com/docs/en/setup", "your personal Claude subscription account"),
        "codex" => ("codex login", "codex login status", "https://developers.openai.com/codex/cli/", "your personal ChatGPT workspace"),
        _ => return None,
    };
    match auth {
        Auth::Missing => Some(format!("Install {runtime} and put it on PATH, then run `{login}`. {url}")),
        Auth::LoggedOut => Some(format!("Run `{login}` and choose {account} for subscription access.")),
        Auth::ProbeFailed => Some(format!("Run `{check}` in this terminal to diagnose the CLI, then retry.")),
        Auth::ManagedSubscription | Auth::ApiKey | Auth::Gateway | Auth::AuthenticatedUnknown => {
            Some(format!("For personal subscription access, run `{login}` and choose {account}."))
        }
        Auth::Subscription => None,
    }
}
