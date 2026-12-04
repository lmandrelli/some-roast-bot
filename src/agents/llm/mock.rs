//! A scripted completion model for tests: no network.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use rig::OneOrMany;
use rig::completion::{
    CompletionError, CompletionModel, CompletionRequest, CompletionResponse, Usage,
};
use rig::message::{AssistantContent, ToolCall, ToolFunction};
use rig::streaming::StreamingCompletionResponse;

/// Answers each request with the next scripted reply, and records the
/// requests. Fails once the script is exhausted.
#[derive(Clone, Default)]
pub struct MockModel {
    replies: Arc<Mutex<VecDeque<Vec<AssistantContent>>>>,
    requests: Arc<Mutex<Vec<CompletionRequest>>>,
}

impl MockModel {
    pub fn new(replies: Vec<Vec<AssistantContent>>) -> Self {
        Self {
            replies: Arc::new(Mutex::new(replies.into())),
            requests: Arc::default(),
        }
    }

    pub fn requests(&self) -> Vec<CompletionRequest> {
        self.requests.lock().unwrap().clone()
    }
}

pub fn text(s: &str) -> AssistantContent {
    AssistantContent::text(s)
}

pub fn tool_call(name: &str, args: &str) -> AssistantContent {
    AssistantContent::ToolCall(ToolCall::new(
        format!("call_{name}"),
        ToolFunction::new(name.into(), serde_json::from_str(args).unwrap()),
    ))
}

impl CompletionModel for MockModel {
    type Response = ();
    type StreamingResponse = ();
    type Client = ();

    fn make(_: &Self::Client, _: impl Into<String>) -> Self {
        Self::default()
    }

    async fn completion(
        &self,
        request: CompletionRequest,
    ) -> Result<CompletionResponse<()>, CompletionError> {
        self.requests.lock().unwrap().push(request);
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| CompletionError::ProviderError("script exhausted".into()))?;
        Ok(CompletionResponse {
            choice: OneOrMany::many(reply).expect("a scripted reply is never empty"),
            usage: Usage {
                input_tokens: 10,
                output_tokens: 5,
                total_tokens: 15,
                cached_input_tokens: 0,
            },
            raw_response: (),
            message_id: None,
        })
    }

    async fn stream(
        &self,
        _: CompletionRequest,
    ) -> Result<StreamingCompletionResponse<()>, CompletionError> {
        Err(CompletionError::ProviderError("no streaming".into()))
    }
}
