//! Logs every step of the agent loop through rig's [`PromptHook`]: each
//! model turn (timing, tokens, raw output), each tool call (arguments) and
//! each tool result (size, excerpt).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rig::agent::{HookAction, PromptHook, ToolCallHookAction};
use rig::completion::{CompletionModel, CompletionResponse, Usage};
use rig::message::{AssistantContent, Message};
use rig::wasm_compat::WasmCompatSend;

use super::run::{describe_message, excerpt};

/// Longest model output logged at info level, in characters.
const OUTPUT_EXCERPT: usize = 2000;
/// Longest tool result logged at info level, in characters.
const TOOL_RESULT_EXCERPT: usize = 300;

/// Counters of one request, shared by the hook and the follow-up calls.
#[derive(Clone, Default)]
pub struct Stats(Arc<Mutex<StatsInner>>);

#[derive(Default)]
struct StatsInner {
    completions: usize,
    tool_calls: usize,
    usage: Usage,
    turn_started: Option<Instant>,
    tools_started: HashMap<String, Instant>,
}

impl Stats {
    fn lock(&self) -> std::sync::MutexGuard<'_, StatsInner> {
        // A panic while logging must not poison the whole request.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a model call and returns its number (1-based).
    pub fn start_completion(&self) -> usize {
        let mut s = self.lock();
        s.completions += 1;
        s.turn_started = Some(Instant::now());
        s.completions
    }

    /// Ends the current model call: adds its usage, returns its duration.
    pub fn end_completion(&self, usage: Usage) -> u64 {
        let mut s = self.lock();
        s.usage += usage;
        s.turn_started
            .take()
            .map_or(0, |t| t.elapsed().as_millis() as u64)
    }

    fn start_tool(&self, id: &str) -> usize {
        let mut s = self.lock();
        s.tool_calls += 1;
        s.tools_started.insert(id.to_string(), Instant::now());
        s.tool_calls
    }

    fn end_tool(&self, id: &str) -> u64 {
        self.lock()
            .tools_started
            .remove(id)
            .map_or(0, |t| t.elapsed().as_millis() as u64)
    }

    pub fn completions(&self) -> usize {
        self.lock().completions
    }

    pub fn tool_calls(&self) -> usize {
        self.lock().tool_calls
    }

    pub fn usage(&self) -> Usage {
        self.lock().usage
    }
}

/// Logs one model response: duration, tokens, tool calls, text output.
pub fn log_response(turn: usize, ms: u64, usage: Usage, choice: &[AssistantContent]) {
    let mut text = String::new();
    let mut reasoning = String::new();
    let mut tools = Vec::new();
    for part in choice {
        match part {
            AssistantContent::Text(t) => text.push_str(&t.text),
            AssistantContent::Reasoning(r) => reasoning.push_str(&r.display_text()),
            AssistantContent::ToolCall(call) => tools.push(call.function.name.as_str()),
            AssistantContent::Image(_) => text.push_str("[image]"),
        }
    }
    tracing::info!(
        turn,
        ms,
        tokens_in = usage.input_tokens,
        tokens_out = usage.output_tokens,
        tokens_cached = usage.cached_input_tokens,
        reasoning_chars = reasoning.chars().count(),
        tool_calls = ?tools,
        "model turn {turn} answered"
    );
    if !text.trim().is_empty() {
        tracing::info!(turn, output = ?excerpt(&text, OUTPUT_EXCERPT), "model turn {turn} output");
    }
    if !reasoning.is_empty() {
        tracing::debug!(turn, reasoning = ?reasoning, "model turn {turn} reasoning");
    }
}

/// The [`PromptHook`] attached to every agent run. It also stops the loop
/// before a new model turn once the tool budget is spent.
#[derive(Clone)]
pub struct TraceHook {
    stats: Stats,
    tools_until: Instant,
}

impl TraceHook {
    pub fn new(stats: Stats, tools_until: Instant) -> Self {
        Self { stats, tools_until }
    }
}

impl<M: CompletionModel> PromptHook<M> for TraceHook {
    fn on_completion_call(
        &self,
        prompt: &Message,
        history: &[Message],
    ) -> impl Future<Output = HookAction> + WasmCompatSend {
        // The first turn always runs; later ones only within the budget.
        if self.stats.completions() > 0 && Instant::now() >= self.tools_until {
            return std::future::ready(HookAction::terminate("tool time budget spent"));
        }
        let turn = self.stats.start_completion();
        tracing::info!(
            turn,
            messages = history.len() + 1,
            "model turn {turn}: calling the model"
        );
        if tracing::enabled!(tracing::Level::TRACE) {
            for (i, message) in history.iter().chain(std::iter::once(prompt)).enumerate() {
                tracing::trace!(turn, i, content = %describe_message(message, true), "request message");
            }
        }
        std::future::ready(HookAction::cont())
    }

    fn on_completion_response(
        &self,
        _prompt: &Message,
        response: &CompletionResponse<M::Response>,
    ) -> impl Future<Output = HookAction> + WasmCompatSend {
        let turn = self.stats.completions();
        let ms = self.stats.end_completion(response.usage);
        let choice: Vec<_> = response.choice.iter().cloned().collect();
        log_response(turn, ms, response.usage, &choice);
        async { HookAction::cont() }
    }

    fn on_tool_call(
        &self,
        tool_name: &str,
        _tool_call_id: Option<String>,
        internal_call_id: &str,
        args: &str,
    ) -> impl Future<Output = ToolCallHookAction> + WasmCompatSend {
        let n = self.stats.start_tool(internal_call_id);
        tracing::info!(n, tool = tool_name, args, "tool call #{n}: {tool_name}");
        async { ToolCallHookAction::cont() }
    }

    fn on_tool_result(
        &self,
        tool_name: &str,
        _tool_call_id: Option<String>,
        internal_call_id: &str,
        _args: &str,
        result: &str,
    ) -> impl Future<Output = HookAction> + WasmCompatSend {
        let ms = self.stats.end_tool(internal_call_id);
        tracing::info!(
            tool = tool_name,
            ms,
            chars = result.chars().count(),
            excerpt = ?excerpt(result, TOOL_RESULT_EXCERPT),
            "tool result: {tool_name}"
        );
        tracing::trace!(tool = tool_name, result, "full tool result");
        async { HookAction::cont() }
    }
}
