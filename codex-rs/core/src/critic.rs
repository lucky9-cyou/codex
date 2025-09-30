//! Critic agent runtime: loads prompt, orchestrates review sessions.

use crate::client::ModelClient;
use crate::client_common::Prompt;
use crate::client_common::ResponseEvent;
use crate::codex::Session;
use crate::config::Config;
use crate::config::CriticAgentConfig;
use crate::protocol::CriticReviewBeginEvent;
use crate::protocol::CriticReviewCompleteEvent;
use crate::protocol::CriticSeverity;
use crate::protocol::Event;
use crate::protocol::EventMsg;
use anyhow::Context;
use anyhow::Result;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseInputItem;
use codex_protocol::models::ResponseItem;
use futures::StreamExt;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::debug;
use tracing::error;
use tracing::info;
use tracing::warn;

/// Default embedded critic prompt
const DEFAULT_CRITIC_PROMPT: &str = include_str!("../critic_prompt.md");

/// Load the critic agent prompt from the configured path or default.
pub fn load_critic_prompt(config: &Config) -> Result<String> {
    if let Some(ref path) = config.critic_agent.prompt_path {
        load_prompt_from_path(path)
    } else {
        Ok(DEFAULT_CRITIC_PROMPT.to_string())
    }
}

fn load_prompt_from_path(path: &PathBuf) -> Result<String> {
    std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read critic prompt from {}", path.display()))
}

/// Run a critic review of the last agent turn.
///
/// This spawns a lightweight review session:
/// 1. Loads the critic prompt
/// 2. Builds a fresh conversation thread with just environment + last agent response
/// 3. Sends to the model
/// 4. Parses the response for findings/severity
/// 5. Emits CriticReviewComplete event
pub(crate) async fn run_critic_review(
    session: Arc<Session>,
    client: &ModelClient,
    critic_config: CriticAgentConfig,
    reviewed_turn_id: String,
    last_agent_message: Option<String>,
) -> bool {
    // Check if critic is enabled
    if !critic_config.enabled {
        return false;
    }

    info!(turn_id = %reviewed_turn_id, "Starting critic review");

    // Emit begin event
    session
        .send_event(Event {
            id: reviewed_turn_id.clone(),
            msg: EventMsg::CriticReviewBegin(CriticReviewBeginEvent {
                reviewed_turn_id: reviewed_turn_id.clone(),
            }),
        })
        .await;

    // Load critic prompt
    let critic_prompt = match load_critic_prompt_from_config(&critic_config) {
        Ok(p) => p,
        Err(e) => {
            error!(error = ?e, "Failed to load critic prompt");
            emit_critic_error(&session, reviewed_turn_id, "Failed to load critic prompt").await;
            return false;
        }
    };

    // Build critic conversation context
    // For now: system prompt + last agent message as user input
    let conversation = vec![ResponseItem::from(ResponseInputItem::Message {
        role: "system".to_string(),
        content: vec![ContentItem::InputText {
            text: critic_prompt.clone(),
        }],
    })];

    // Add the last agent message as the content to review
    if let Some(ref msg) = last_agent_message {
        let review_request = format!(
            "Please review the following agent response:\n\n{msg}\n\nProvide your critique."
        );

        let conversation = vec![
            conversation[0].clone(),
            ResponseItem::from(ResponseInputItem::Message {
                role: "user".to_string(),
                content: vec![ContentItem::InputText {
                    text: review_request,
                }],
            }),
        ];

        // Call the model for review
        let response = match call_critic_model(client, conversation).await {
            Ok(r) => r,
            Err(e) => {
                error!(error = ?e, "Critic model call failed");
                emit_critic_error(&session, reviewed_turn_id, &format!("Model error: {e}")).await;
                return false;
            }
        };

        // Parse findings from response
        let (severity, requires_intervention) = parse_critic_response(&response, &critic_config);

        // Emit complete event
        if requires_intervention {
            session
                .send_event(Event {
                    id: reviewed_turn_id.clone(),
                    msg: EventMsg::CriticInterventionRequired(
                        crate::protocol::CriticInterventionRequiredEvent {
                            reviewed_turn_id,
                            findings: response,
                            severity: severity.unwrap_or(CriticSeverity::P1),
                        },
                    ),
                })
                .await;
            return true;
        } else {
            session
                .send_event(Event {
                    id: reviewed_turn_id.clone(),
                    msg: EventMsg::CriticReviewComplete(CriticReviewCompleteEvent {
                        reviewed_turn_id,
                        findings: response,
                        severity,
                        requires_intervention: false,
                    }),
                })
                .await;
            return false;
        }
    } else {
        debug!("No agent message to review, skipping critic");
        return false;
    }
}

async fn emit_critic_error(session: &Session, reviewed_turn_id: String, error_msg: &str) {
    session
        .send_event(Event {
            id: reviewed_turn_id.clone(),
            msg: EventMsg::CriticReviewComplete(CriticReviewCompleteEvent {
                reviewed_turn_id,
                findings: format!("Error: {error_msg}"),
                severity: None,
                requires_intervention: false,
            }),
        })
        .await;
}

pub fn load_critic_prompt_from_config(critic_config: &CriticAgentConfig) -> Result<String> {
    if let Some(ref path) = critic_config.prompt_path {
        load_prompt_from_path(path)
    } else {
        Ok(DEFAULT_CRITIC_PROMPT.to_string())
    }
}

async fn call_critic_model(
    client: &ModelClient,
    conversation: Vec<ResponseItem>,
) -> Result<String> {
    debug!("Calling critic model with {} messages", conversation.len());

    let prompt = Prompt {
        input: conversation,
        tools: vec![], // Critic has no tools (read-only review)
        base_instructions_override: None,
        output_schema: None,
    };

    let mut stream = client.stream(&prompt).await?;
    let mut accumulated_text = String::new();

    while let Some(event) = stream.next().await {
        match event? {
            ResponseEvent::OutputTextDelta(text) => {
                accumulated_text.push_str(&text);
            }
            ResponseEvent::Completed { .. } => {
                break;
            }
            ResponseEvent::OutputItemDone(_) | ResponseEvent::Created => {
                // Ignore
            }
            ResponseEvent::ReasoningSummaryDelta(_)
            | ResponseEvent::ReasoningContentDelta(_)
            | ResponseEvent::ReasoningSummaryPartAdded => {
                // Log but don't include reasoning in findings
            }
            ResponseEvent::WebSearchCallBegin { .. } => {
                warn!("Critic attempted web search - should not be allowed");
            }
            ResponseEvent::RateLimits(_) => {
                // Ignore
            }
        }
    }

    if accumulated_text.is_empty() {
        warn!("Critic returned empty response");
        Ok("No issues found.".to_string())
    } else {
        Ok(accumulated_text)
    }
}

fn parse_critic_response(
    response: &str,
    critic_config: &CriticAgentConfig,
) -> (Option<CriticSeverity>, bool) {
    // Simple heuristic parser:
    // - Look for severity markers like "P0", "P1", etc.
    // - Check if intervention is needed based on keywords or configured priority threshold

    let severity = if response.contains("P0") {
        Some(CriticSeverity::P0)
    } else if response.contains("P1") {
        Some(CriticSeverity::P1)
    } else if response.contains("P2") {
        Some(CriticSeverity::P2)
    } else if response.contains("P3") {
        Some(CriticSeverity::P3)
    } else {
        None
    };

    // Determine if intervention is required
    let requires_intervention = if critic_config.auto_pause_on_findings {
        // If auto_pause is on, require intervention for any finding
        !response.trim().is_empty()
    } else if let (Some(sev), Some(threshold)) = (severity, critic_config.intervention_priority) {
        // Compare severity against threshold
        let sev_num = match sev {
            CriticSeverity::P0 => 0,
            CriticSeverity::P1 => 1,
            CriticSeverity::P2 => 2,
            CriticSeverity::P3 => 3,
        };
        let threshold_num = match threshold {
            crate::config_types::CriticPriority::P0 => 0,
            crate::config_types::CriticPriority::P1 => 1,
            crate::config_types::CriticPriority::P2 => 2,
            crate::config_types::CriticPriority::P3 => 3,
        };
        sev_num <= threshold_num
    } else {
        false
    };

    (severity, requires_intervention)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_prompt_loads() {
        let prompt = DEFAULT_CRITIC_PROMPT;
        assert!(!prompt.is_empty());
        assert!(prompt.contains("Critic"));
    }
}
