//! Managed project chat only. Keep the provider stream byte-for-byte for
//! OpenClaw. A draft is display-only and never enters history or a save path.
use super::*;
use crate::analyst::ProjectProgress;
use std::io::{BufRead, BufReader};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    action: String,
    answer: String,
}

fn answer(content: &str) -> Option<String> {
    // Complete a partial string locally. Escapes and split Unicode sequences
    // must parse before display. Do not hunt for JSON inside other text.
    let draft: Draft = serde_json::from_str(&format!("{content}\"}}")).ok()?;
    (matches!(draft.action.as_str(), "answer" | "test") && !draft.answer.trim().is_empty())
        .then_some(draft.answer)
}

pub(super) fn read(input: impl Read, raw: &mut Vec<u8>, progress: &ProjectProgress) -> Result<()> {
    let mut input = BufReader::new(input);
    let mut content = String::new();
    let mut sent = 0;
    loop {
        let offset = raw.len();
        if input.read_until(b'\n', raw)? == 0 {
            break;
        }
        let Some(line) = raw[offset..].strip_prefix(b"data:") else {
            continue;
        };
        let Ok(event) = serde_json::from_slice::<V>(line) else {
            continue;
        };
        let choice = &event["choices"][0];
        let delta = &choice["delta"];
        if choice["index"] != 0
            || !delta["tool_calls"].is_null()
            || !delta["function_call"].is_null()
        {
            input.read_to_end(raw)?;
            break;
        }
        let Some(text) = delta["content"].as_str() else {
            continue;
        };
        if content.len() + text.len() > 4096 {
            input.read_to_end(raw)?;
            break;
        }
        content.push_str(text);
        if (sent == 0 || content.len() >= sent + 8)
            && let Some(draft) = answer(&content)
        {
            progress("draft", &draft);
            sent = content.len();
        }
    }
    Ok(())
}

#[test]
fn preview_is_plain_answer_only_and_preserves_the_original_stream() -> Result<()> {
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(Vec::new()));
    let output = seen.clone();
    let progress: ProjectProgress =
        Arc::new(move |_, text| output.lock().unwrap().push(text.to_string()));
    let mut body = String::new();
    for delta in [
        json!({"reasoning_content":"private"}),
        json!({"content":r#"{"action":"answer","answer":"Café"#}),
        json!({"content":r#" at \"the close\""#}),
        json!({"tool_calls":[{"arguments":"hidden"}]}),
        json!({"content":"never display"}),
    ] {
        body.push_str(&format!(
            "data: {}\r\n\r\n",
            json!({"choices":[{"index":0,"delta":delta}]})
        ));
    }
    let mut raw = vec![];
    read(body.as_bytes(), &mut raw, &progress)?;
    assert_eq!(raw, body.as_bytes());
    assert_eq!(*seen.lock().unwrap(), ["Café", "Café at \"the close\""]);
    for invalid in [
        r#"{"action":"edit","answer":"save"#,
        r#"{"action":"answer","patch":{},"answer":"save"#,
        r#"private {"action":"test","answer":"draft"#,
    ] {
        assert!(answer(invalid).is_none());
    }
    Ok(())
}
