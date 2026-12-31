//! Which field a JSON error is about. serde_json reports a line and a column; a person needs `tasks[2].est_pct`.

enum Level {
    Object { key: String },
    Array { index: usize },
}

/// The path of the value that is being read at this line and column (both from serde_json, counted from 1, in bytes).
pub fn field_at(content: &[u8], line: usize, column: usize) -> String {
    let line_start: usize = content.split_inclusive(|byte| *byte == b'\n').take(line.saturating_sub(1)).map(<[u8]>::len).sum();
    let end = (line_start + column).saturating_sub(1);
    let mut levels: Vec<Level> = Vec::new();
    let mut text: Option<Vec<u8>> = None; // the string being read
    let mut last_text = String::new();
    let mut escaped = false;
    for byte in content.iter().take(end) {
        if let Some(read) = &mut text {
            if *byte == b'"' && !escaped {
                last_text = String::from_utf8_lossy(read).into_owned();
                text = None;
            } else {
                escaped = *byte == b'\\' && !escaped;
                read.push(*byte);
            }
            continue;
        }
        match byte {
            b'"' => text = Some(Vec::new()),
            b'{' => levels.push(Level::Object { key: String::new() }),
            b'[' => levels.push(Level::Array { index: 0 }),
            b'}' | b']' => drop(levels.pop()),
            b':' => {
                if let Some(Level::Object { key }) = levels.last_mut() {
                    *key = std::mem::take(&mut last_text);
                }
            }
            b',' => match levels.last_mut() {
                Some(Level::Array { index }) => *index += 1,
                Some(Level::Object { key }) => key.clear(),
                None => {}
            },
            _ => {}
        }
    }
    let mut path = String::new();
    for level in &levels {
        match level {
            Level::Object { key } if key.is_empty() => {}
            Level::Object { key } if path.is_empty() => path.push_str(key),
            Level::Object { key } => path.push_str(&format!(".{key}")),
            Level::Array { index } => path.push_str(&format!("[{index}]")),
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::field_at;
    use crate::model::Board;

    fn field_of(content: &str) -> String {
        match serde_json::from_str::<Board>(content) {
            Ok(_) => "no error".to_string(),
            Err(e) => field_at(content.as_bytes(), e.line(), e.column()),
        }
    }

    #[test]
    fn names_the_field_with_the_wrong_type() {
        assert_eq!(field_of(r#"{"tasks": 5}"#), "tasks");
        assert_eq!(field_of(r#"{"tasks": {"a": 1}}"#), "tasks");
        assert_eq!(field_of("{\"tasks\": [\n {\"id\": \"T1\", \"status\": \"READY\"},\n {\"id\": \"T2\", \"status\": \"READY\",\n  \"est_pct\": \"four\"}]}"), "tasks[1].est_pct");
        assert_eq!(field_of(r#"{"loop": {"note": "a, \"b\": [", "status": 7}, "tasks": []}"#), "loop.status");
        assert_eq!(field_of(r#"{"tasks": [{"id": "T1", "status": "READY", "writes": ["a", 2]}]}"#), "tasks[0].writes[1]");
        assert_eq!(field_of(r#"{"tasks": [], "calib": {"t1": 1, "t2": "x"}}"#), "calib.t2");
        assert_eq!(field_of(r#"{"tasks": [{"status": "READY"}]}"#), "tasks[0].status"); // id is missing here
    }
}
