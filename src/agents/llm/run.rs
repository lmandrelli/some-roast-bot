//! The agent loop: one run with tools under a turn limit, follow-up calls
//! without tools on the same history, a timeout per request, and the
//! request span that ties all the logs of one request together.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rig::OneOrMany;
use rig::agent::{Agent, PromptRequest};
use rig::completion::{Completion, CompletionModel, PromptError};
use rig::message::{AssistantContent, Message, ToolChoice, ToolResultContent, UserContent};

use super::hook::{Stats, TraceHook, log_response};
use crate::error::LlmError;

/// Bounds of one request.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// rig's `max_turns`: how many tool round-trips the model may chain
    /// (rig allows `max_turns + 2` model calls in total).
    pub max_turns: usize,
    /// Time after which the agent run starts no new model turn with tools:
    /// the model then answers without tools from what it found.
    pub tool_budget: Duration,
    /// Wall-clock budget of the whole request, link previews included.
    pub timeout: Duration,
}

// A turn of GLM 5.3 Flash takes 5 to 70 s (hidden reasoning), so a roast
// with one search often needs more than a minute, and OpenRouter is
// sometimes much slower: the timeouts leave room for it.
pub const ROAST_LIMITS: Limits = Limits {
    max_turns: 10,
    tool_budget: Duration::from_secs(120),
    timeout: Duration::from_secs(300),
};
pub const ASK_LIMITS: Limits = ROAST_LIMITS;
pub const RESEARCH_LIMITS: Limits = Limits {
    max_turns: 20,
    tool_budget: Duration::from_secs(240),
    timeout: Duration::from_secs(480),
};

/// Sent when the turn limit or the tool budget is hit: the answer comes
/// from what the model already found.
const FINAL_ANSWER_PROMPT: &str = "You have used all your tool calls. Do not search any more: answer now with what you already found, following your instructions and their output format exactly.";

/// What an agent run produced.
pub struct Run {
    /// Text of the last model answer.
    pub text: String,
    /// The whole conversation: user message, tool calls and results, answers.
    pub history: Vec<Message>,
    pub stats: Stats,
}

static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

/// Span of one request: every log line of a roast carries `req{id=… agent=…}`.
pub fn request_span(agent: &'static str) -> tracing::Span {
    let id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    tracing::info_span!("req", id, agent)
}

/// Runs `fut` within `limit`, or fails with [`LlmError::Timeout`].
pub async fn with_timeout<T>(
    limit: Duration,
    fut: impl Future<Output = Result<T, LlmError>>,
) -> Result<T, LlmError> {
    tokio::time::timeout(limit, fut)
        .await
        .unwrap_or_else(|_| Err(LlmError::Timeout(limit.as_secs())))
}

/// Runs the agent with its tools on `message`, logging every turn.
///
/// When the turn limit or the tool budget is hit, the model is asked for a
/// final answer without tools on the same history; if that fails too, the
/// last text it wrote along the way is used.
pub async fn run_agent<M>(
    agent: &Agent<M>,
    message: Message,
    limits: Limits,
) -> Result<Run, LlmError>
where
    M: CompletionModel + 'static,
{
    let stats = Stats::default();
    let mut history = Vec::new();
    let started = Instant::now();
    let hook = TraceHook::new(stats.clone(), started + limits.tool_budget);
    let result = PromptRequest::from_agent(agent, message)
        .with_history(&mut history)
        .extended_details()
        .max_turns(limits.max_turns)
        .with_hook(hook)
        .await;
    let text = match result {
        Ok(response) => response.output,
        Err(e @ (PromptError::MaxTurnsError { .. } | PromptError::PromptCancelled { .. })) => {
            let reason = match e {
                PromptError::MaxTurnsError { .. } => "turn limit reached",
                _ => "tool time budget spent",
            };
            tracing::warn!(
                max_turns = limits.max_turns,
                tool_calls = stats.tool_calls(),
                ms = started.elapsed().as_millis() as u64,
                "{reason}: asking for a final answer without tools"
            );
            match follow_up(
                agent,
                &mut history,
                &stats,
                FINAL_ANSWER_PROMPT,
                "final answer",
            )
            .await
            {
                Ok(text) => text,
                Err(e) => match last_assistant_text(&history) {
                    Some(text) => {
                        tracing::warn!(error = %e, "final answer failed: using the last text the model wrote");
                        text
                    }
                    None => return Err(e),
                },
            }
        }
        Err(e) => return Err(LlmError::Completion(e.to_string())),
    };
    let usage = stats.usage();
    tracing::info!(
        ms = started.elapsed().as_millis() as u64,
        completions = stats.completions(),
        tool_calls = stats.tool_calls(),
        tokens_in = usage.input_tokens,
        tokens_out = usage.output_tokens,
        "agent run finished"
    );
    Ok(Run {
        text,
        history,
        stats,
    })
}

/// One more model call on `history`, with `instruction` as the user message
/// and tools disabled. Both are appended to `history` when it answers.
pub async fn follow_up<M>(
    agent: &Agent<M>,
    history: &mut Vec<Message>,
    stats: &Stats,
    instruction: &str,
    step: &'static str,
) -> Result<String, LlmError>
where
    M: CompletionModel,
{
    let prompt = Message::user(instruction);
    let turn = stats.start_completion();
    tracing::info!(turn, step, "model turn {turn}: {step} without tools");
    tracing::debug!(turn, step, instruction, "follow-up instruction");
    let response = agent
        .completion(prompt.clone(), history.clone())
        .await
        .map_err(|e| LlmError::Completion(e.to_string()))?
        .tool_choice(ToolChoice::None)
        .send()
        .await
        .map_err(|e| LlmError::Completion(e.to_string()))?;
    let ms = stats.end_completion(response.usage);
    let choice: Vec<_> = response.choice.iter().cloned().collect();
    log_response(turn, ms, response.usage, &choice);

    let text = choice
        .iter()
        .filter_map(|part| match part {
            AssistantContent::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    if choice
        .iter()
        .any(|part| matches!(part, AssistantContent::ToolCall(_)))
    {
        tracing::warn!(
            step,
            "the model asked for a tool although tools are off: ignored"
        );
    }
    if text.trim().is_empty() {
        return Err(LlmError::EmptyResponse);
    }
    // Only the text goes into the history: a tool call without its result
    // would make the next request invalid.
    history.push(prompt);
    history.push(Message::Assistant {
        id: response.message_id,
        content: OneOrMany::one(AssistantContent::text(text.clone())),
    });
    Ok(text)
}

/// Last non-empty text the model wrote in `history`.
fn last_assistant_text(history: &[Message]) -> Option<String> {
    history.iter().rev().find_map(|message| match message {
        Message::Assistant { content, .. } => {
            let text = content
                .iter()
                .filter_map(|part| match part {
                    AssistantContent::Text(t) => Some(t.text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!text.trim().is_empty()).then_some(text)
        }
        Message::User { .. } => None,
    })
}

/// At most `max` characters of `s`, with the number of characters cut.
pub fn excerpt(s: &str, max: usize) -> String {
    let total = s.chars().count();
    if total <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max).collect();
    format!("{head}… (+{} chars)", total - max)
}

/// Readable dump of a message for the logs. Images are never dumped;
/// tool results and reasoning are cut unless `full`.
pub fn describe_message(message: &Message, full: bool) -> String {
    let cut = |s: &str| if full { s.to_string() } else { excerpt(s, 300) };
    let parts: Vec<String> = match message {
        Message::User { content } => content
            .iter()
            .map(|part| match part {
                UserContent::Text(t) => t.text.clone(),
                UserContent::Image(_) => "[image]".into(),
                UserContent::ToolResult(result) => {
                    let text: String = result
                        .content
                        .iter()
                        .map(|c| match c {
                            ToolResultContent::Text(t) => t.text.clone(),
                            ToolResultContent::Image(_) => "[image]".into(),
                        })
                        .collect();
                    format!("[tool result {}] {}", result.id, cut(&text))
                }
                UserContent::Audio(_) => "[audio]".into(),
                UserContent::Video(_) => "[video]".into(),
                UserContent::Document(_) => "[document]".into(),
            })
            .collect(),
        Message::Assistant { content, .. } => content
            .iter()
            .map(|part| match part {
                AssistantContent::Text(t) => t.text.clone(),
                AssistantContent::ToolCall(call) => {
                    format!(
                        "[tool call] {}({})",
                        call.function.name, call.function.arguments
                    )
                }
                AssistantContent::Reasoning(r) => format!("[reasoning] {}", cut(&r.display_text())),
                AssistantContent::Image(_) => "[image]".into(),
            })
            .collect(),
    };
    let role = match message {
        Message::User { .. } => "user",
        Message::Assistant { .. } => "assistant",
    };
    format!("{role}: {}", parts.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::llm::mock::{MockModel, text, tool_call};

    fn limits(max_turns: usize) -> Limits {
        Limits {
            max_turns,
            ..ROAST_LIMITS
        }
    }

    #[test]
    fn excerpt_cuts_on_characters() {
        assert_eq!(excerpt("héhé", 10), "héhé");
        assert_eq!(excerpt("héhého", 3), "héh… (+3 chars)");
    }

    #[tokio::test]
    async fn timeout_is_a_clean_error() {
        let result: Result<(), _> =
            with_timeout(Duration::from_millis(10), std::future::pending()).await;
        assert!(matches!(result, Err(LlmError::Timeout(_))));
    }

    #[tokio::test]
    async fn turn_limit_ends_with_a_final_answer_without_tools() {
        // The model keeps searching: rig allows max_turns + 2 calls.
        let model = MockModel::new(vec![
            vec![tool_call("web_search_exa", r#"{"query":"a"}"#)],
            vec![tool_call("web_search_exa", r#"{"query":"b"}"#)],
            vec![text("voilà ce que j'ai trouvé")],
        ]);
        let agent = rig::agent::AgentBuilder::new(model.clone()).build();
        let run = run_agent(&agent, Message::user("roast"), limits(0))
            .await
            .unwrap();
        assert_eq!(run.text, "voilà ce que j'ai trouvé");
        let requests = model.requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[2].tool_choice, Some(ToolChoice::None));
        assert_eq!(run.stats.completions(), 3);
        assert_eq!(run.stats.tool_calls(), 2);
    }

    #[tokio::test]
    async fn turn_limit_falls_back_to_the_last_text() {
        let model = MockModel::new(vec![
            vec![text("je cherche"), tool_call("web_search_exa", "{}")],
            vec![tool_call("web_search_exa", "{}")],
            // The final call gets no reply: the mock fails.
        ]);
        let agent = rig::agent::AgentBuilder::new(model).build();
        let run = run_agent(&agent, Message::user("roast"), limits(0))
            .await
            .unwrap();
        assert_eq!(run.text, "je cherche");
    }

    #[tokio::test]
    async fn spent_tool_budget_ends_with_a_final_answer_without_tools() {
        let model = MockModel::new(vec![
            vec![tool_call("web_search_exa", "{}")],
            vec![text("réponse sans outil")],
        ]);
        let agent = rig::agent::AgentBuilder::new(model.clone()).build();
        let no_time = Limits {
            tool_budget: Duration::ZERO,
            ..limits(10)
        };
        let run = run_agent(&agent, Message::user("roast"), no_time)
            .await
            .unwrap();
        assert_eq!(run.text, "réponse sans outil");
        let requests = model.requests();
        // The first turn always runs; the second is the final answer.
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].tool_choice, Some(ToolChoice::None));
    }

    #[tokio::test]
    async fn follow_up_keeps_the_history_and_disables_tools() {
        let model = MockModel::new(vec![vec![text("first")], vec![text("second")]]);
        let agent = rig::agent::AgentBuilder::new(model.clone()).build();
        let mut run = run_agent(&agent, Message::user("roast"), limits(3))
            .await
            .unwrap();
        assert_eq!(run.history.len(), 2);
        let again = follow_up(&agent, &mut run.history, &run.stats, "fix it", "correction")
            .await
            .unwrap();
        assert_eq!(again, "second");
        assert_eq!(run.history.len(), 4);
        let request = &model.requests()[1];
        assert_eq!(request.tool_choice, Some(ToolChoice::None));
        // user, first answer, then the correction as the prompt.
        assert_eq!(request.chat_history.len(), 3);
    }
}
