//! Bind a result review to the host's immutable challenge. OpenClaw may
//! shorten a tool result before sending the next chat request.
use super::*;

// A Value sorts keys, putting "id" after potentially large "evidence".
// Serialize the nonce first, outside all untrusted nested objects.
pub(super) struct Review {
    header: String,
    pub(super) file: String,
}

impl Review {
    pub(super) fn new(packet: &V) -> Result<Self> {
        Self::with_id(packet, packet["id"].as_str().context("Missing review ID")?)
    }

    pub(super) fn project(packet: &V) -> Result<Self> {
        Self::with_id(packet, &hex::encode(rand::random::<[u8; 8]>()))
    }

    fn with_id(packet: &V, id: &str) -> Result<Self> {
        #[derive(serde::Serialize)]
        struct Input<'a> {
            id: &'a str,
            #[serde(flatten)]
            fields: std::collections::BTreeMap<&'a str, &'a V>,
        }
        let fields = packet
            .as_object()
            .context("Expected review object")?
            .iter()
            .filter(|(k, _)| k.as_str() != "id")
            .map(|(k, v)| (k.as_str(), v))
            .collect();
        let mut file = serde_json::to_string(&Input { id, fields })?;
        let header = format!(r#"{{"id":{},"#, json!(id));
        // A tool can skip a long first line entirely. Keep the receipt
        // readable even for a snapshot accompanied by a large chat history.
        if file.len() > 8192 {
            file.insert(header.len(), '\n');
        }
        Ok(Self { header, file })
    }

    // Only a tool receipt from this session can supply the fresh header.
    // Use the exact staged bytes, never a path or a payload from the guest.
    // A review has one immutable input. Once OpenClaw has received it, a
    // second read cannot add evidence. Stop local models looping on the
    // read tool and constrain the final answer to the required object.
    pub(super) fn prepare(&self, chat: &mut V, final_json: bool) -> Result<&'static str> {
        let status = self.bind(chat);
        if final_json && matches!(status, "complete" | "restored") {
            let fields = chat.as_object_mut().context("Invalid review request")?;
            fields.remove("tools");
            fields.remove("tool_choice");
            chat["response_format"] = json!({"type":"json_object"});
        }
        Ok(status)
    }

    // Check the final request afresh in case context pruning dropped a read.
    fn bind(&self, chat: &mut V) -> &'static str {
        for msg in chat["messages"].as_array_mut().into_iter().flatten() {
            if msg["role"] != "tool" {
                continue;
            }
            let content = &mut msg["content"];
            if let Some(parts) = content.as_array_mut() {
                for part in parts {
                    if let Some(status) = self.check(&mut part["text"]) {
                        return status;
                    }
                }
            } else if let Some(status) = self.check(content) {
                return status;
            }
        }
        "missing"
    }

    fn check(&self, text: &mut V) -> Option<&'static str> {
        let s = text.as_str()?;
        if s.contains(&self.file) {
            return Some("complete");
        }
        if !s.contains(&self.header) {
            return None;
        }
        *text = V::String(self.file.clone());
        Some("restored")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_local_review_tools_only_after_the_verified_read() -> Result<()> {
        let review = Review::new(&json!({"id":"1234567890abcdef","input":"test"}))?;
        let mut chat = json!({"messages":[],"tools":["read"],"tool_choice":"auto"});
        let original = chat.clone();
        assert_eq!(review.prepare(&mut chat, true)?, "missing");
        assert_eq!(chat, original);
        chat["messages"] = json!([{"role":"tool","content":review.file}]);
        let with_read = chat.clone();
        assert_eq!(review.prepare(&mut chat, false)?, "complete");
        assert_eq!(chat, with_read);
        assert_eq!(review.prepare(&mut chat, true)?, "complete");
        assert!(chat.get("tools").is_none() && chat.get("tool_choice").is_none());
        assert_eq!(chat["response_format"]["type"], "json_object");
        assert_eq!(chat["messages"], with_read["messages"]);
        Ok(())
    }

    #[test]
    fn large_review_survives_a_clipped_read_without_losing_evidence() {
        let packet = json!({"id":"1234567890abcdef","questions":["Which moved?"],
            "evidence":{"measurements":"x".repeat(6800), "instruments":[{"id":"feed", "name":"y".repeat(1950)}]},
            "answer":{"summary":"A rose."},"mandate":"Compare A and B."});
        assert!(
            serde_json::to_string_pretty(&packet)
                .unwrap()
                .find("1234567890abcdef")
                .unwrap()
                > 8000
        );
        let review = Review::new(&packet).unwrap();
        assert!(review.file.starts_with(r#"{"id":"1234567890abcdef","#));
        assert_eq!(serde_json::from_str::<V>(&review.file).unwrap(), packet);
        let clipped = format!("{}[truncated]", &review.file[..8000]);
        for content in [json!(clipped), json!([{"type":"text","text":clipped}])] {
            let mut chat = json!({"messages":[{"role":"tool","content":content}]});
            assert_eq!(review.bind(&mut chat), "restored");
            let body = &chat["messages"][0]["content"];
            assert_eq!(
                body.as_str().or_else(|| body[0]["text"].as_str()).unwrap(),
                review.file
            );
            let original = chat.clone();
            assert_eq!(review.bind(&mut chat), "complete");
            assert_eq!(chat, original);
        }
    }

    #[test]
    fn project_read_is_restored_alongside_a_subsequent_calculation() -> Result<()> {
        let packet = json!({"request":"Compare both quotes", "snapshot":{"prices":[1,2]}, "history":"x".repeat(9000)});
        let staged = Review::project(&packet)?;
        assert_eq!(staged.file.lines().next(), Some(staged.header.as_str()));
        let mut contents: V = serde_json::from_str(&staged.file)?;
        assert_eq!(contents["id"].as_str().unwrap().len(), 16);
        assert_ne!(staged.header, Review::project(&packet)?.header);
        contents.as_object_mut().unwrap().remove("id");
        assert_eq!(contents, packet);
        let mut chat = json!({"messages":[
            {"role":"tool","content":format!("{}...",staged.header)},
            {"role":"tool","content":"2 minus 1 equals 1"}
        ]});
        assert_eq!(staged.bind(&mut chat), "restored");
        assert_eq!(chat["messages"][0]["content"], staged.file);
        assert_eq!(chat["messages"][1]["content"], "2 minus 1 equals 1");
        assert_eq!(staged.bind(&mut chat), "complete");
        Ok(())
    }

    #[test]
    fn never_inject_a_challenge_without_its_own_tool_receipt() {
        let review =
            Review::new(&json!({"id":"1234567890abcdef","evidence":{"quotes":[1]}})).unwrap();
        for (role, text) in [
            ("user", review.header.as_str()),
            ("assistant", review.header.as_str()),
            ("tool", r#"{"id":"fedcba0987654321","evidence":"stale"}"#),
            ("tool", "1234567890abcdef"),
            ("tool", "read failed"),
        ] {
            let mut chat = json!({"messages":[{"role":role,"content":text}]});
            let original = chat.clone();
            assert_eq!(review.bind(&mut chat), "missing");
            assert_eq!(chat, original);
        }
    }
}
