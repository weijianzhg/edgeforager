//! One bounded recovery inside the host relay. No partial text or tool calls
//! have reached OpenClaw when the model reports a length finish.
use super::{Duration, Instant, Result, V, ensure, json, model};

const MAX_REQUESTS: usize = 32;

pub(super) struct Turn {
    requests: usize,
    pub retried: bool,
    reasoning: Option<u64>,
}

impl Turn {
    pub fn new(spec: &V, role: &str, files: bool) -> Self {
        let reasoning = match (spec["backend"].as_str(), role) {
            (Some("llama-server"), "validator") => Some(256),
            (Some("llama-server"), "documents") => Some(512),
            (Some("llama-server"), "analyst") if files => Some(512),
            _ => None,
        };
        Self {
            requests: 0,
            retried: false,
            reasoning,
        }
    }

    pub fn request<T>(
        &mut self,
        mut chat: V,
        time: Duration,
        mut send: impl FnMut(V, Duration) -> Result<T>,
    ) -> Result<T> {
        ensure!(
            self.requests < MAX_REQUESTS,
            "Exceeded OpenShell request budget"
        );
        self.requests += 1;
        let Some(reasoning) = self.reasoning else {
            return send(chat, time);
        };
        // Leave most of the configured completion allowance for tool calls and JSON.
        let limit = chat["max_completion_tokens"]
            .as_u64()
            .or_else(|| chat["max_tokens"].as_u64())
            .unwrap_or(2048);
        let budget = reasoning.min(limit / 4);
        chat["reasoning_budget_tokens"] = json!(budget);
        if self.retried || self.requests == MAX_REQUESTS || budget <= 128 {
            return send(chat, time);
        }
        let start = Instant::now();
        let first = send(chat.clone(), time);
        if !matches!(&first, Err(e) if e.is::<model::OutputLimit>()) {
            return first;
        }
        let left = time.saturating_sub(start.elapsed());
        if left <= Duration::from_secs(5) {
            return first;
        }
        self.retried = true;
        self.requests += 1;
        super::direct_answer(&mut chat);
        send(chat, left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    #[test]
    fn retries_only_the_current_completion_once_within_the_same_turn() {
        let mut turn = Turn::new(&json!({"backend":"llama-server"}), "analyst", true);
        let chat =
            json!({"max_tokens":2048,"messages":[{"role":"tool","content":"existing result"}]});
        let mut attempts = 0;
        let time = Duration::from_secs(90);
        let reply = turn
            .request(chat.clone(), time, |req, left| {
                attempts += 1;
                assert!(left <= time);
                assert_eq!(req["messages"], chat["messages"]);
                assert_eq!(req["max_tokens"], 2048);
                if attempts == 1 {
                    assert_eq!(req["reasoning_budget_tokens"], 512);
                    bail!(model::OutputLimit(Some(2048)))
                }
                assert_eq!(req["chat_template_kwargs"]["enable_thinking"], false);
                assert_eq!(req["reasoning_budget_tokens"], 128);
                assert_eq!(req["reasoning_effort"], "none");
                Ok("complete")
            })
            .unwrap();
        assert_eq!(reply, "complete");
        assert!(turn.retried);
        assert!(
            turn.request::<()>(chat, time, |_, _| {
                attempts += 1;
                bail!(model::OutputLimit(None))
            })
            .is_err()
        );
        assert_eq!(attempts, 3);
    }

    #[test]
    fn validator_and_retry_guards() {
        for (backend, role, files) in [
            ("bedrock", "validator", false),
            ("external-openai", "documents", true),
            ("llama-server", "analyst", false),
        ] {
            let mut turn = Turn::new(&json!({"backend":backend}), role, files);
            let chat = json!({"max_tokens":2048});
            assert!(
                turn.request::<()>(chat.clone(), Duration::from_secs(90), |v, _| {
                    assert_eq!(v, chat);
                    bail!(model::OutputLimit(None))
                })
                .is_err()
            );
            assert_eq!(turn.requests, 1);
        }
        let mut turn = Turn::new(&json!({"backend":"llama-server"}), "validator", false);
        for (time, length) in [(90, false), (4, true), (90, true)] {
            if time == 90 && length {
                turn.requests = MAX_REQUESTS - 1;
            }
            let calls = turn.requests;
            assert!(
                turn.request::<()>(json!({}), Duration::from_secs(time), |req, _| {
                    assert_eq!(req["reasoning_budget_tokens"], 256);
                    if length {
                        bail!(model::OutputLimit(None))
                    }
                    bail!("Incomplete model stream")
                })
                .is_err()
            );
            assert_eq!(turn.requests, calls + 1);
            assert!(!turn.retried);
        }
        assert!(
            turn.request::<()>(json!({}), Duration::from_secs(90), |_, _| unreachable!())
                .is_err()
        );
    }
}
