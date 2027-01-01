//! What a change or a command can do that nobody can take back: lose data, or reach something outside this computer. Found
//! from what is there, since a draft may not say it.

use serde_json::Value;

use crate::cmd::review;
use crate::cmd::testdiff::is_test_file;
use crate::landing::{Repo, field};
use crate::{Failure, git, proof};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Danger {
    /// Drops or migrates data: a check on fake data can show that nothing is lost.
    Data,
    /// Deploys, publishes or pushes: only the person decides it.
    Outside,
}

/// A program, and the words that follow it with only options between them.
const COMMANDS: [(Danger, &str, &[&str]); 42] = [
    (Danger::Data, "prisma", &["migrate deploy", "migrate reset", "db push"]),
    (Danger::Data, "supabase", &["db push", "db reset", "migration up"]),
    (Danger::Data, "alembic", &["upgrade", "downgrade"]),
    (Danger::Data, "manage.py", &["migrate", "flush"]),
    (Danger::Data, "knex", &["migrate:latest", "migrate:rollback"]),
    (Danger::Data, "flyway", &["migrate", "clean"]),
    (Danger::Data, "liquibase", &["update", "drop-all"]),
    (Danger::Data, "typeorm", &["migration:run", "schema:drop"]),
    (Danger::Data, "diesel", &["migration run", "database reset"]),
    (Danger::Data, "dropdb", &[""]),
    (Danger::Data, "redis-cli", &["flushall", "flushdb"]),
    (Danger::Data, "aws", &["s3 rm", "s3 rb"]),
    (Danger::Data, "gsutil", &["rm"]),
    (Danger::Outside, "git", &["push"]),
    (Danger::Outside, "gh", &["release create", "pr merge", "workflow run"]),
    (Danger::Outside, "npm", &["publish"]),
    (Danger::Outside, "pnpm", &["publish"]),
    (Danger::Outside, "yarn", &["publish", "npm publish"]),
    (Danger::Outside, "cargo", &["publish"]),
    (Danger::Outside, "twine", &["upload"]),
    (Danger::Outside, "gem", &["push"]),
    (Danger::Outside, "docker", &["push"]),
    (Danger::Outside, "kubectl", &["apply", "delete", "create", "replace", "set", "rollout"]),
    (Danger::Outside, "helm", &["install", "upgrade", "uninstall", "rollback"]),
    (Danger::Outside, "terraform", &["apply", "destroy"]),
    (Danger::Outside, "tofu", &["apply", "destroy"]),
    (Danger::Outside, "pulumi", &["up", "destroy"]),
    (Danger::Outside, "cdk", &["deploy", "destroy"]),
    (Danger::Outside, "serverless", &["deploy", "remove"]),
    (Danger::Outside, "sls", &["deploy", "remove"]),
    (Danger::Outside, "vercel", &["deploy", "--prod"]),
    (Danger::Outside, "netlify", &["deploy"]),
    (Danger::Outside, "wrangler", &["deploy", "publish"]),
    (Danger::Outside, "fly", &["deploy"]),
    (Danger::Outside, "flyctl", &["deploy"]),
    (Danger::Outside, "firebase", &["deploy"]),
    (Danger::Outside, "gcloud", &["app deploy", "run deploy", "functions deploy"]),
    (Danger::Outside, "eb", &["deploy"]),
    (Danger::Outside, "eas", &["submit", "update"]),
    (Danger::Outside, "fastlane", &["release", "deploy", "beta"]),
    (Danger::Outside, "ansible-playbook", &[""]),
    (Danger::Outside, "supabase", &["functions deploy"]),
];

/// In a line of code, whatever its case and spaces.
const LOSES_DATA: [&str; 15] = [
    "drop table", "drop column", "drop database", "drop schema", "truncate table", "droptable(", "dropcolumn(", "drop_table", "drop_column",
    "removecolumn(", "remove_column", "dropdatabase(", "dropcollection(", "deletemany({})", "deletemany()",
];

/// All that a command line does that cannot be taken back, in its own words.
pub fn in_command(line: &str) -> Vec<(Danger, String)> {
    let mut found = Vec::new();
    for part in line.split([';', '&', '|', '\n', '(', ')', '`', '"', '\'', '{', '}', ',']) {
        let words: Vec<&str> = part.split_whitespace().collect();
        if words.contains(&"--dry-run") || words.iter().any(|word| word.starts_with("--dry-run=")) {
            continue;
        }
        for (at, word) in words.iter().enumerate() {
            let program = word.rsplit('/').next().unwrap_or(word);
            for (danger, _, subs) in COMMANDS.iter().filter(|(_, name, _)| *name == program) {
                let rest = words.get(at + 1..).unwrap_or_default();
                if let Some(sub) = subs.iter().find(|sub| follows(rest, sub)) {
                    found.push((*danger, format!("{program} {sub}").trim().to_string()));
                }
            }
            if let Some(task) = program.strip_prefix("db:").filter(|task| ["drop", "reset", "migrate", "rollback", "schema:load"].contains(task)) {
                found.push((Danger::Data, format!("db:{task}")));
            }
        }
    }
    found
}

/// Do these words come next, after options and what an option takes?
fn follows(words: &[&str], wanted: &str) -> bool {
    let wanted: Vec<&str> = wanted.split(' ').filter(|word| !word.is_empty()).collect();
    for at in 0..=words.len() {
        if words.get(at..).is_some_and(|rest| rest.starts_with(&wanted)) {
            return true;
        }
        let is_option = |at: usize| words.get(at).is_some_and(|word| word.starts_with('-'));
        if !is_option(at) && !(at > 0 && is_option(at - 1)) {
            return false;
        }
    }
    false
}

/// What a line of code does that cannot be taken back.
fn in_code(line: &str) -> Vec<(Danger, String)> {
    let plain = line.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if ["#", "//", "--", "*", "<!--"].iter().any(|comment| plain.starts_with(comment)) {
        return Vec::new();
    }
    let mut found = in_command(line);
    if let Some(what) = LOSES_DATA.iter().find(|what| plain.contains(**what)) {
        found.push((Danger::Data, what.trim_end_matches('(').to_string()));
    } else if plain.contains("delete from ") && !plain.contains(" where") {
        found.push((Danger::Data, "delete from, without where on that line".to_string()));
    }
    found
}

/// A file that changes how data is stored when somebody runs it.
fn is_migration(file: &str) -> bool {
    let mut folders = file.split('/').rev().skip(1);
    folders.any(|folder| matches!(folder.to_ascii_lowercase().as_str(), "migrations" | "migration" | "migrate")) || file.contains("alembic/versions/")
}

/// Text for people, and tests: what they name is not done by the change.
fn is_harmless(file: &str) -> bool {
    let end = file.rsplit('.').next().unwrap_or_default();
    matches!(end, "md" | "mdx" | "txt" | "rst" | "adoc" | "lock") || file.ends_with("package-lock.json") || is_test_file(file.as_bytes())
}

/// `(danger, "file:line: what")` for what a diff without context lines adds.
fn in_diff(diff: &str) -> Vec<(Danger, String)> {
    let (mut found, mut file, mut at, mut in_header) = (Vec::new(), String::new(), 0usize, true);
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            (in_header, file) = (true, String::new());
        } else if in_header && let Some(name) = line.strip_prefix("+++ b/") {
            file = if is_harmless(name) { String::new() } else { name.to_string() };
            if is_migration(&file) {
                found.push((Danger::Data, format!("{file}: a migration")));
            }
        } else if line.starts_with("@@ ") {
            in_header = false;
            let start = line.split('+').nth(1).and_then(|new| new.split([',', ' ']).next());
            at = start.and_then(|start| start.parse().ok()).unwrap_or(0);
        } else if !in_header && let Some(added) = line.strip_prefix('+') {
            if !file.is_empty() {
                found.extend(in_code(added).into_iter().map(|(danger, what)| (danger, format!("{file}:{at}: {what}"))));
            }
            at += 1;
        }
    }
    found
}

impl Repo<'_> {
    /// What a landing by hand added to the change, in a resolved conflict for example. What the change itself has is asked
    /// about before. The person's yes counts when it came after the landing.
    pub fn danger_in_landing(&self, base: &str, tip: &str, landed: &str) -> Result<Option<String>, Failure> {
        let parent = self.rev(&format!("{landed}^1")).unwrap_or_default();
        if landed == tip || parent.is_empty() {
            return Ok(None);
        }
        let what = |found: Vec<(Danger, String)>| -> Vec<(Danger, String)> {
            found.into_iter().map(|(danger, text)| (danger, text.split(':').enumerate().filter(|(at, _)| *at != 1).map(|(_, part)| part).collect::<Vec<_>>().join(":"))).collect()
        };
        let known = what(self.dangers(base, tip)?);
        let is_protected = self.needed_checks().iter().any(|check| check.data);
        let mut new = what(self.dangers(&parent, landed)?);
        new.retain(|one| !known.contains(one) && (one.0 == Danger::Outside || !is_protected));
        let when = self.read(&["log", "-1", "--format=%ct", landed]).unwrap_or_default().trim().parse::<f64>().unwrap_or(f64::MAX);
        let id = format!("{}-risk", self.fid);
        let last = proof::records_in(&self.state.join("decisions.jsonl")).into_iter().rfind(|entry| field(entry, "id") == id);
        let is_yes = last.is_some_and(|yes| field(&yes, "by") == "person" && proof::is_approve(field(&yes, "decision")) && yes.get("at").and_then(Value::as_f64).is_some_and(|at| at >= when));
        if new.is_empty() || is_yes {
            return Ok(None);
        }
        let list: String = new.iter().take(10).map(|(_, what)| format!("\n    {what}")).collect();
        Ok(Some(format!(
            "  the landing {} itself adds what can lose data or reaches outside, and {} did not have it:{list}\n  Only the person's own yes counts (unattended: lbo.sh park): lbo.sh decide --by person {id} \"<question>\" \"APPROVE\" \"<why>\"",
            landed.get(..9).unwrap_or(landed), self.fid
        )))
    }

    pub fn dangers(&self, base: &str, tip: &str) -> Result<Vec<(Danger, String)>, Failure> {
        let args = ["-c", "core.quotePath=false", "diff", "-U0", "--no-renames", "--no-ext-diff", "--no-color", "--src-prefix=a/", "--dst-prefix=b/", "--diff-filter=AM", base, tip];
        let answer = git::command(&self.root, &args).output().ok().filter(|answer| answer.status.success());
        let Some(answer) = answer else { return Err(Failure::new(1, format!("git could not compare {base} with {tip}"))) };
        Ok(in_diff(&String::from_utf8_lossy(&answer.stdout)))
    }

    /// What the change adds that can lose data while no check protects it, or that reaches outside, with the way on.
    pub fn danger_missing(&self, base: &str, tip: &str) -> Result<Option<String>, Failure> {
        let found = self.dangers(base, tip)?;
        let is_protected = self.needed_checks().iter().any(|check| check.data);
        let open: Vec<&(Danger, String)> = found.iter().filter(|(danger, _)| *danger == Danger::Outside || !is_protected).collect();
        if open.is_empty() || self.approved_now("risk", tip) {
            return Ok(None);
        }
        let list = |wanted: Danger| {
            let all: Vec<&str> = open.iter().filter(|(danger, _)| *danger == wanted).map(|(_, what)| what.as_str()).collect();
            let more = all.len().saturating_sub(10);
            let shown: String = all.iter().take(10).map(|what| format!("\n    {what}")).collect();
            if more > 0 { format!("{shown}\n    and {more} more") } else { shown }
        };
        let (data, outside, fid) = (list(Danger::Data), list(Danger::Outside), &self.fid);
        let mut text = String::new();
        if !data.is_empty() {
            text.push_str(&format!("  it can lose data, and no check shows on fake data that it does not:{data}\n  Name that check: lbo.sh backlog set {fid} '{{\"checks\": [...], \"data_risk\": \"<what could be lost>\", \"data_checks\": [\"<the check on fake data>\"]}}'\n"));
        }
        if !outside.is_empty() {
            text.push_str(&format!("  it deploys, publishes or pushes:{outside}\n"));
        }
        text.push_str(&format!("  {}nly the person's own yes counts (unattended: lbo.sh park): lbo.sh decide --by person {fid}-risk \"<question>\" \"APPROVE\" \"<why>\"", if data.is_empty() { "O" } else { "Otherwise o" }));
        Ok(Some(text))
    }

    /// Nothing leaves this computer while a critical decision taken in the person's name is not confirmed, whoever types it.
    pub fn refused_release(&self, command: &str) -> Option<String> {
        let (_, what) = in_command(command).into_iter().find(|(danger, _)| *danger == Danger::Outside)?;
        let open = match review::critical(&self.state, &self.root) {
            Ok(open) if open.is_empty() => return None,
            Ok(open) => format!("critical decisions taken in the person's name are not confirmed yet: {}. The person confirms them with: lbo.sh review", open.join(", ")),
            Err(failure) => format!("lbo cannot tell whether a critical decision waits for the person: {}", failure.message),
        };
        Some(format!("no check was run: {what} reaches outside this computer, and {open}"))
    }

    /// May this command run here? One that reaches outside needs the person's yes to exactly this command; one that can
    /// lose data needs it in an unattended session, unless it is one of the requirement's data checks.
    pub fn refused_command(&self, command: &str, is_unattended: bool) -> Option<String> {
        let all = in_command(command);
        let (danger, what) = all.iter().find(|(danger, _)| *danger == Danger::Outside).or(all.first()).cloned()?;
        if danger == Danger::Data && (!is_unattended || self.needed_checks().iter().any(|check| check.data && check.cmd.as_deref() == Some(command))) {
            return None;
        }
        let id = format!("{}-risk", self.fid);
        // a no names no command: it takes back every yes before it
        let about = |entry: &&Value| field(entry, "id") == id && (field(entry, "check") == command || !proof::is_approve(field(entry, "decision")));
        let last = proof::records_in(&self.state.join("decisions.jsonl")).into_iter().rfind(|entry| about(&entry));
        if last.is_some_and(|yes| field(&yes, "by") == "person" && proof::is_approve(field(&yes, "decision"))) {
            return None;
        }
        let (does, other) = match danger {
            Danger::Data => ("can lose data", "\n  It works on fake data: name it in data_checks of the requirement (lbo.sh backlog set)."),
            Danger::Outside => ("reaches outside this computer", ""),
        };
        Some(format!(
            "no check was run: {what} {does}, and the draft's word is not enough for that.{other}\n  Only the person's own yes to this command counts (unattended: lbo.sh park): lbo.sh decide --by person --check \"<exact command>\" {id} \"<question>\" \"APPROVE\" \"<why>\""
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Danger, in_command, in_diff};

    #[test]
    fn commands() {
        let outside = ["git push", "git -C x push origin main", "make && npm publish", "CI=1 npx wrangler deploy --env prod", "sh -c 'kubectl --context a apply -f x'", "/usr/bin/terraform apply", "vercel --prod"];
        assert!(outside.iter().all(|text| in_command(text).iter().any(|(danger, _)| *danger == Danger::Outside)));
        let data = ["npx prisma migrate reset --force", "dropdb app", "bin/rails db:drop", "python manage.py migrate", "aws --profile x s3 rm s3://b --recursive"];
        assert!(data.iter().all(|text| in_command(text).iter().any(|(danger, _)| *danger == Danger::Data)));
        for text in ["git stash push", "npm publish --dry-run", "make deploy-docs", "cargo test push", "git log --grep push", "npm test", "terraform plan", "kubectl get pods"] {
            assert!(in_command(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn diffs() {
        let found = |file: &str, line: &str| in_diff(&format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1,0 +7,2 @@\n+x\n+{line}\n"));
        assert_eq!(found("src/a.sql", "DROP  TABLE users;"), [(Danger::Data, "src/a.sql:8: drop table".to_string())]);
        assert_eq!(found("db/migrations/1.py", "pass"), [(Danger::Data, "db/migrations/1.py: a migration".to_string())]);
        assert_eq!(found(".github/workflows/x.yml", "  - run: npm publish"), [(Danger::Outside, ".github/workflows/x.yml:8: npm publish".to_string())]);
        assert_eq!(found("package.json", "\"deploy\": \"wrangler deploy\","), [(Danger::Outside, "package.json:8: wrangler deploy".to_string())]);
        assert_eq!(found("a.py", "db.run('DELETE FROM users')").len(), 1);
        for (file, line) in [("README.md", "npm publish"), ("tests/a.sql", "drop table x"), ("a.py", "# drop table x"), ("a.py", "DELETE FROM a WHERE id = 1"), ("a.rs", "text.truncate(3)")] {
            assert_eq!(found(file, line), [], "{file} {line}");
        }
    }
}
