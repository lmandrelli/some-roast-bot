//! The model, its Exa MCP tools, and the agent loop every request runs.

mod hook;
#[cfg(test)]
pub mod mock;
mod run;

pub use run::{
    ASK_LIMITS, Limits, RESEARCH_LIMITS, ROAST_LIMITS, Run, describe_message, excerpt, follow_up,
    request_span, run_agent, with_timeout,
};

use std::time::Instant;

use crate::config::Config;
use crate::error::LlmError;
use rig::client::{CompletionClient, ProviderClient};
use rig::providers::openai::CompletionsClient;
use rmcp::{model::ClientInfo, service::ServiceExt, transport::StreamableHttpClientTransport};

/// Opaque handle to the running MCP session.
/// Callers must hold this value alive for as long as the agent's tools
/// might be invoked — dropping it closes the transport.
pub type McpSession = rmcp::service::RunningService<rmcp::RoleClient, ClientInfo>;

/// The agent every request runs: the configured model with the Exa tools.
pub type RoastAgent = rig::agent::Agent<rig::providers::openai::CompletionModel>;

pub struct LlmService {
    model_name: String,
    coach_model_name: Option<String>,
    model_providers: Vec<String>,
    reasoning_effort: Option<String>,
    magic_word: String,
}

impl LlmService {
    pub fn new(config: &Config) -> Self {
        Self {
            model_name: config.model_name.clone(),
            coach_model_name: config.coach_model_name.clone(),
            model_providers: config.model_providers.clone(),
            reasoning_effort: config.reasoning_effort.clone(),
            magic_word: config.magic_word.clone(),
        }
    }

    /// Primary model identifier used for roasts and commands.
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    /// Model identifier used by the Coach agent (`COACH_MODEL_NAME` or fallback to `MODEL_NAME`).
    pub fn coach_model_name(&self) -> &str {
        self.coach_model_name.as_deref().unwrap_or(&self.model_name)
    }

    /// Magic word (already lowercased) that activates the easter-egg
    /// override in every agent.
    pub fn magic_word(&self) -> &str {
        &self.magic_word
    }

    /// Build a tool-less agent (no MCP connection), used by the Coach agent.
    pub fn build_plain_agent(&self, model_name: &str, preamble: &str) -> RoastAgent {
        tracing::info!(
            model = %model_name,
            reasoning = ?self.reasoning_effort,
            "building plain agent (no MCP)"
        );
        let openai_client = CompletionsClient::from_env();
        let model = openai_client.completion_model(model_name);
        let mut builder = rig::agent::AgentBuilder::new(model).preamble(preamble);
        // Only apply MODEL_PROVIDERS when using the primary model.
        let providers = if model_name == self.model_name {
            self.model_providers.as_slice()
        } else {
            &[]
        };
        if let Some(params) = request_params(providers, self.reasoning_effort.as_deref()) {
            builder = builder.additional_params(params);
        }
        builder.build()
    }

    /// Build an agent with Exa MCP web-search tools.
    /// All roast agents get Exa access; behaviour is controlled via the preamble.
    ///
    /// Every call opens a fresh MCP connection on purpose: a long-lived MCP
    /// session used to break the bot for good after one error.
    ///
    /// Returns both the agent **and** the MCP session handle.  The session
    /// **must** be kept alive (not dropped) for the entire duration of any
    /// prompt call, otherwise tool calls will fail with "Transport closed".
    pub async fn build_agent(
        &self,
        intent: &crate::agents::intent::Intent,
    ) -> Result<(RoastAgent, McpSession), LlmError> {
        tracing::info!(
            model = %self.model_name,
            providers = ?self.model_providers,
            reasoning = ?self.reasoning_effort,
            "building agent: connecting to Exa MCP"
        );
        let started = Instant::now();
        let openai_client = CompletionsClient::from_env();
        let model = openai_client.completion_model(&self.model_name);

        let transport = StreamableHttpClientTransport::from_uri("https://mcp.exa.ai/mcp");
        let service = ClientInfo::default()
            .serve(transport)
            .await
            .map_err(|e| LlmError::McpConnection(e.to_string()))?;

        let tools = service
            .list_tools(Default::default())
            .await
            .map_err(|e| LlmError::McpToolListing(e.to_string()))?;

        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            tools = ?tools.tools.iter().map(|t| &t.name).collect::<Vec<_>>(),
            "MCP connected"
        );

        let mut builder = rig::agent::AgentBuilder::new(model)
            .preamble(&intent.preamble)
            .rmcp_tools(tools.tools, service.peer().clone());
        if let Some(params) =
            request_params(&self.model_providers, self.reasoning_effort.as_deref())
        {
            builder = builder.additional_params(params);
        }
        let agent = builder.build();

        Ok((agent, service))
    }
}

/// Extra OpenRouter fields of every request: the `provider` routing (only
/// these endpoints, in this order) and the reasoning effort (`REASONING_EFFORT`).
///
/// With its default reasoning, GLM 5.3 Flash sometimes thinks for minutes
/// (10–19k reasoning tokens for six alexandrines, past the timeout); any
/// explicit effort caps it to a few hundred tokens.
fn request_params(providers: &[String], effort: Option<&str>) -> Option<serde_json::Value> {
    let mut params = serde_json::Map::new();
    if let Some(effort) = effort {
        params.insert("reasoning".into(), serde_json::json!({ "effort": effort }));
    }
    if !providers.is_empty() {
        params.insert(
            "provider".into(),
            serde_json::json!({ "order": providers, "allow_fallbacks": false }),
        );
    }
    (!params.is_empty()).then_some(serde_json::Value::Object(params))
}

#[cfg(test)]
mod tests {
    use super::request_params;

    #[test]
    fn routes_only_listed_providers_in_order_with_the_effort() {
        assert_eq!(request_params(&[], None), None);
        assert_eq!(
            request_params(&[], Some("high")).unwrap(),
            serde_json::json!({ "reasoning": { "effort": "high" } })
        );
        assert_eq!(
            request_params(&["z-ai/fp8".into(), "fireworks".into()], None).unwrap(),
            serde_json::json!({
                "provider": { "order": ["z-ai/fp8", "fireworks"], "allow_fallbacks": false }
            })
        );
    }
}
