mod channel;
mod microsoft;
mod parse;
pub mod register;
mod truth;
pub use channel::roast_channel;
pub use microsoft::roast_microsoft;
pub use parse::{RoastOutput, parse_roast_response};
pub use truth::roast_truth;

use std::time::Instant;

use rig::agent::Agent;
use rig::completion::CompletionModel;
use tracing::Instrument;

use crate::{
    agents::{
        intent::Intent,
        llm::{self, LlmService, ROAST_LIMITS, Run},
        prompt::prompt_message,
    },
    bot::context::{ChannelContext, repost},
    error::LlmError,
};

/// Correction calls allowed after an answer that is not valid JSON.
const MAX_CORRECTIONS: usize = 2;

/// Points the model at the message the trigger replies to, when there is one.
pub fn reply_hint(context: &ChannelContext) -> Option<String> {
    let trigger = context.messages.iter().find(|m| m.is_trigger)?;
    let (id, author) = trigger.reply_to.as_ref()?;
    let replies_to_self = author.as_ref().is_some_and(|a| a.is_self);
    let position = context.messages.iter().position(|m| m.id == *id);
    // A reply to the bot's conversion of a friend's link is about the post.
    let conversion = match position {
        Some(index) => repost::describe_target(&context.messages, index)
            .map(|what| format!("message #{} ({what})", index + 1)),
        None => trigger
            .reply_quote
            .as_deref()
            .filter(|_| replies_to_self)
            .and_then(repost::quoted_links)
            .map(|links| {
                format!(
                    "an older automatic conversion of a {} link (quoted on its ↳ line)",
                    repost::networks(&links)
                )
            }),
    };
    if let Some(conversion) = conversion {
        return Some(format!(
            "The [TRIGGER] replies to {conversion}. That is not your own joke: the target is the shared post and the member who chose to share it, unless the trigger clearly names another one. If the conversion visibly failed, the provider named there is fair game too, not the member."
        ));
    }
    if replies_to_self {
        let number = context
            .messages
            .iter()
            .position(|m| m.id == *id)
            .map(|i| format!("#{}", i + 1))
            .unwrap_or_else(|| "an older message".into());
        // A GIF or link sent alone: its preview title is the reaction.
        let reaction = trigger
            .embeds
            .iter()
            .find_map(|e| e.title.as_deref())
            .filter(|_| !trigger.content.trim().contains(' '))
            .map(|title| format!(" (« {title} »)"))
            .unwrap_or_default();
        return Some(format!(
            "The [TRIGGER] is {name}'s reaction{reaction} to your own message {number}: answer it. If that message gave someone another friend's line or got a fact wrong, own it in a few words; else hit back at {name}. Do not roast your message as if a friend wrote it.",
            name = trigger.author.name
        ));
    }
    let author = author
        .as_ref()
        .map(|a| a.name.as_str())
        .unwrap_or("someone");
    Some(match context.messages.iter().position(|m| m.id == *id) {
        Some(index) if crate::bot::context::is_bare(&trigger.content) => format!(
            "The [TRIGGER] says nothing besides your mention: it points at message #{} by {author}. Roast {author} on that message, including what its link, image or forwarded content shows.",
            index + 1
        ),
        Some(index) => format!(
            "The [TRIGGER] replies to message #{} by {author}: that is your target, unless the trigger clearly names another one.",
            index + 1
        ),
        None if trigger.reply_quote.is_some() => format!(
            "The [TRIGGER] replies to an older message by {author}, quoted on its ↳ line: that is your target, unless the trigger clearly names another one."
        ),
        None => "The [TRIGGER] replies to a deleted message: work out the target from the recent conversation.".to_string(),
    })
}

/// Runs one roast end to end, under the request timeout, in its own
/// request span: link previews, images, agent with tools, JSON checks.
async fn run_roast(
    llm: &LlmService,
    agent_name: &'static str,
    intent: Intent,
    context: &ChannelContext,
) -> Result<RoastOutput, LlmError> {
    async move {
        let started = Instant::now();
        log_trigger(context);
        intent.log();
        let result = llm::with_timeout(ROAST_LIMITS.timeout, roast(llm, &intent, context)).await;
        let ms = started.elapsed().as_millis() as u64;
        match &result {
            Ok(output) => tracing::info!(
                ms,
                response = ?output.response,
                topic = ?output.topic,
                "roast done"
            ),
            Err(e) => tracing::error!(ms, error = %e, "roast failed"),
        }
        result
    }
    .instrument(llm::request_span(agent_name))
    .await
}

async fn roast(
    llm: &LlmService,
    intent: &Intent,
    context: &ChannelContext,
) -> Result<RoastOutput, LlmError> {
    let mut context = context.clone();
    let step = Instant::now();
    let embeds_before = embed_count(&context);
    crate::agents::links::add_link_previews(&mut context).await;
    tracing::info!(
        ms = step.elapsed().as_millis() as u64,
        added = embed_count(&context) - embeds_before,
        "link previews"
    );

    let step = Instant::now();
    let images = crate::agents::images::load_context_images(&context).await;
    tracing::info!(
        ms = step.elapsed().as_millis() as u64,
        count = images.len(),
        "images loaded"
    );

    let (agent, _session) = llm.build_agent(intent).await?;
    let message = prompt_message(intent.text(), &context, &images);
    tracing::debug!(content = %llm::describe_message(&message, true), "user message");

    let mut run = llm::run_agent(&agent, message, ROAST_LIMITS).await?;
    let output = parse_or_correct(&agent, &mut run).await?;
    if !output.extra.is_empty() {
        tracing::info!(
            analysis = %serde_json::Value::Object(output.extra.clone()),
            "extra fields in the answer (logged, not sent)"
        );
    }
    let usage = run.stats.usage();
    tracing::info!(
        completions = run.stats.completions(),
        tool_calls = run.stats.tool_calls(),
        tokens_in = usage.input_tokens,
        tokens_out = usage.output_tokens,
        "roast totals"
    );
    Ok(output)
}

/// Parses the answer; when it is not valid JSON, asks the model to correct
/// it on the same conversation (tool results included) without tools.
/// Last resort: the answer as plain text, when that cannot leak JSON.
async fn parse_or_correct<M: CompletionModel>(
    agent: &Agent<M>,
    run: &mut Run,
) -> Result<RoastOutput, LlmError> {
    let mut answers = vec![run.text.clone()];
    for attempt in 0..=MAX_CORRECTIONS {
        let raw = answers.last().expect("at least one answer");
        let error = match parse_roast_response(raw) {
            Ok(output) => {
                if attempt > 0 {
                    tracing::info!(corrections = attempt, "answer corrected");
                }
                return Ok(output);
            }
            Err(e) => e,
        };
        tracing::warn!(
            attempt,
            error = %error,
            answer = ?llm::excerpt(raw, 500),
            "answer is not valid roast JSON"
        );
        if attempt == MAX_CORRECTIONS {
            break;
        }
        match llm::follow_up(
            agent,
            &mut run.history,
            &run.stats,
            &correction_prompt(&error),
            "JSON correction",
        )
        .await
        {
            Ok(text) => answers.push(text),
            Err(e) => {
                tracing::warn!(error = %e, "correction call failed");
                break;
            }
        }
    }
    match answers.iter().find_map(|a| parse::plain_text_response(a)) {
        Some(output) => {
            tracing::warn!("no valid JSON: sending the plain-text answer as the response");
            Ok(output)
        }
        None => Err(LlmError::Parse(format!(
            "no valid roast JSON after {} correction(s)",
            answers.len() - 1
        ))),
    }
}

fn correction_prompt(error: &LlmError) -> String {
    format!(
        "Your previous answer does not follow the required output format ({error}). Reply again with ONLY the JSON object your instructions ask for, e.g. {{\"response\":\"...\"}} (with \"topic\" when your instructions ask for it), keeping the same content. No tool call, no text before or after it, no code fence."
    )
}

fn embed_count(context: &ChannelContext) -> usize {
    context.messages.iter().map(|m| m.embeds.len()).sum()
}

/// Who triggered the roast, where, and with what.
fn log_trigger(context: &ChannelContext) {
    let trigger = context.messages.iter().find(|m| m.is_trigger);
    tracing::info!(
        author = trigger.map(|m| m.author.name.as_str()).unwrap_or("?"),
        msg_id = %trigger.map(|m| m.id.get()).unwrap_or_default(),
        channel = %format!("{}#{}", context.guild_name, context.channel_name),
        transcript = context.messages.len(),
        trigger = ?llm::excerpt(context.trigger_content().unwrap_or(""), 200),
        "roast request"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::llm::mock::{MockModel, text};
    use rig::message::{Message, ToolChoice};

    async fn first_run(model: &MockModel) -> (Agent<MockModel>, Run) {
        let agent = rig::agent::AgentBuilder::new(model.clone()).build();
        let run = llm::run_agent(&agent, Message::user("roast"), ROAST_LIMITS)
            .await
            .unwrap();
        (agent, run)
    }

    #[tokio::test]
    async fn valid_answer_needs_no_correction() {
        let model = MockModel::new(vec![vec![text(
            "Voilà : {\"response\":\"ok\",\"target\":\"Kevin\"}",
        )]]);
        let (agent, mut run) = first_run(&model).await;
        let out = parse_or_correct(&agent, &mut run).await.unwrap();
        assert_eq!(out.response, "ok");
        assert!(out.extra.contains_key("target"));
        assert_eq!(model.requests().len(), 1);
    }

    #[tokio::test]
    async fn invalid_answer_is_corrected_on_the_same_history_without_tools() {
        let model = MockModel::new(vec![
            vec![text("{\"response\": \"cassé\"")],
            vec![text("{\"response\":\"réparé\",\"topic\":\"Teams\"}")],
        ]);
        let (agent, mut run) = first_run(&model).await;
        let out = parse_or_correct(&agent, &mut run).await.unwrap();
        assert_eq!(out.response, "réparé");
        assert_eq!(out.topic.as_deref(), Some("Teams"));

        let requests = model.requests();
        assert_eq!(requests.len(), 2);
        let correction = &requests[1];
        assert_eq!(correction.tool_choice, Some(ToolChoice::None));
        // First user message, the broken answer, then the correction.
        let history: Vec<_> = correction.chat_history.iter().collect();
        assert_eq!(history.len(), 3);
        assert_eq!(history[0], &Message::user("roast"));
        let Message::User { content } = history[2] else {
            panic!("the correction is a user message");
        };
        let rig::message::UserContent::Text(t) = content.first() else {
            panic!("text");
        };
        assert!(t.text.contains("required output format"));
    }

    #[tokio::test]
    async fn plain_text_is_the_last_resort() {
        let model = MockModel::new(vec![
            vec![text("Un roast sans JSON, efficace.")],
            vec![text("toujours pas")],
            vec![text("{toujours cassé")],
        ]);
        let (agent, mut run) = first_run(&model).await;
        let out = parse_or_correct(&agent, &mut run).await.unwrap();
        assert_eq!(out.response, "Un roast sans JSON, efficace.");
        assert_eq!(model.requests().len(), 1 + MAX_CORRECTIONS);
    }

    #[tokio::test]
    async fn broken_json_everywhere_is_an_error() {
        let model = MockModel::new(vec![vec![text("{\"response\": \"cassé")]]);
        let (agent, mut run) = first_run(&model).await;
        // The correction call fails (script exhausted): no plain text either.
        assert!(matches!(
            parse_or_correct(&agent, &mut run).await,
            Err(LlmError::Parse(_))
        ));
    }
}
