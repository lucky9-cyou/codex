//! Planner agent: decomposes tasks into structured, reviewable plans.

use crate::client::ModelClient;
use crate::client_common::Prompt;
use crate::client_common::ResponseEvent;
use crate::codex::Session;
use crate::config::PlannerAgentConfig;
use crate::protocol::Complexity;
use crate::protocol::Event;
use crate::protocol::EventMsg;
use crate::protocol::PlanGenerationBeginEvent;
use crate::protocol::PlanProposedEvent;
use crate::protocol::PlanStep;
use crate::protocol::PlanningContext;
use crate::protocol::StepType;
use anyhow::Context;
use anyhow::Result;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseInputItem;
use codex_protocol::models::ResponseItem;
use futures::StreamExt;
use std::sync::Arc;
use tracing::debug;
use tracing::info;
use tracing::warn;
use uuid::Uuid;

/// Default embedded planner prompt
const DEFAULT_PLANNER_PROMPT: &str = include_str!("../planner_prompt.md");

/// Load the planner agent prompt from the configured path or default.
pub fn load_planner_prompt(config: &PlannerAgentConfig) -> Result<String> {
    if let Some(ref path) = config.prompt_path {
        std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read planner prompt from {}", path.display()))
    } else {
        Ok(DEFAULT_PLANNER_PROMPT.to_string())
    }
}

/// State for an active planning session
pub struct PlanningSession {
    pub plan_id: String,
    pub task_description: String,
    pub iteration: u8,
    pub conversation_history: Vec<ResponseItem>,
    pub current_plan: Option<PlanProposedEvent>,
}

impl PlanningSession {
    pub fn new(task_description: String) -> Self {
        Self {
            plan_id: Uuid::new_v4().to_string(),
            task_description,
            iteration: 0,
            conversation_history: Vec::new(),
            current_plan: None,
        }
    }
}

/// Generate initial plan from user task.
///
/// This function:
/// 1. Emits PlanGenerationBegin event
/// 2. Loads planner prompt
/// 3. Calls model with task + context
/// 4. Parses response into structured PlanProposedEvent
/// 5. Emits PlanProposed event for user approval
pub(crate) async fn generate_plan(
    session: Arc<Session>,
    client: &ModelClient,
    _planner_prompt: String,
    task_description: String,
    context: Option<PlanningContext>,
) -> Result<PlanningSession> {
    let mut planning_session = PlanningSession::new(task_description.clone());

    info!(plan_id = %planning_session.plan_id, "Starting plan generation");

    // Emit begin event
    session
        .send_event(Event {
            id: planning_session.plan_id.clone(),
            msg: EventMsg::PlanGenerationBegin(PlanGenerationBeginEvent {
                plan_id: planning_session.plan_id.clone(),
                task_description: task_description.clone(),
            }),
        })
        .await;

    // Build context message
    let context_text = if let Some(ctx) = context {
        let files_list = ctx
            .relevant_files
            .iter()
            .map(|p| format!("  - {}", p.display()))
            .collect::<Vec<_>>()
            .join("\n");

        let errors_list = if !ctx.recent_errors.is_empty() {
            format!(
                "\n\n## Recent Errors\n{}",
                ctx.recent_errors
                    .iter()
                    .map(|e| format!("- {e}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        } else {
            String::new()
        };

        format!(
            "\n\n## Project Context\n### Relevant Files\n{}\n### Git Status\n{}{}",
            files_list,
            ctx.git_status
                .unwrap_or_else(|| "No git repository".to_string()),
            errors_list
        )
    } else {
        String::new()
    };

    // Construct planning request
    let planning_request = format!(
        "# User Task\n\n{}{}\n\nPlease generate a detailed, structured plan.",
        task_description, context_text
    );

    // For now, placeholder - actual implementation needs ModelClient integration

    // Build conversation for planner
    let conversation = vec![
        ResponseItem::from(ResponseInputItem::Message {
            role: "system".to_string(),
            content: vec![ContentItem::InputText {
                text: _planner_prompt,
            }],
        }),
        ResponseItem::from(ResponseInputItem::Message {
            role: "user".to_string(),
            content: vec![ContentItem::InputText {
                text: planning_request,
            }],
        }),
    ];

    planning_session.conversation_history = conversation.clone();

    let response = call_planner_model(client, conversation).await?;

    // Parse plan from response
    let proposed_plan = parse_plan_from_response(
        &response,
        &planning_session.plan_id,
        &task_description,
        planning_session.iteration + 1,
    )?;

    planning_session.current_plan = Some(proposed_plan.clone());
    planning_session.iteration += 1;

    // Emit plan for approval
    session
        .send_event(Event {
            id: planning_session.plan_id.clone(),
            msg: EventMsg::PlanProposed(proposed_plan),
        })
        .await;

    Ok(planning_session)
}

/// Refine plan based on user feedback.
pub(crate) async fn refine_plan(
    session: Arc<Session>,
    client: &ModelClient,
    planning_session: &mut PlanningSession,
    user_feedback: String,
    max_iterations: u8,
) -> Result<()> {
    if planning_session.iteration >= max_iterations {
        return Err(anyhow::anyhow!(
            "Maximum planning iterations ({}) reached",
            max_iterations
        ));
    }

    info!(
        plan_id = %planning_session.plan_id,
        iteration = planning_session.iteration,
        "Refining plan based on feedback"
    );

    // For now, placeholder - needs full implementation
    let refinement_request = format!(
        "User feedback on the plan:\n\n{user_feedback}\n\nPlease revise the plan accordingly."
    );

    // Add user feedback to conversation history
    planning_session.conversation_history.push(
        ResponseInputItem::Message {
            role: "user".to_string(),
            content: vec![ContentItem::InputText {
                text: refinement_request,
            }],
        }
        .into(),
    );

    let response =
        call_planner_model(client, planning_session.conversation_history.clone()).await?;

    // Add assistant response to history
    planning_session.conversation_history.push(
        ResponseInputItem::Message {
            role: "assistant".to_string(),
            content: vec![ContentItem::OutputText {
                text: response.clone(),
            }],
        }
        .into(),
    );

    // Parse refined plan
    let proposed_plan = parse_plan_from_response(
        &response,
        &planning_session.plan_id,
        &planning_session.task_description,
        planning_session.iteration + 1,
    )?;

    planning_session.current_plan = Some(proposed_plan.clone());
    planning_session.iteration += 1;

    // Emit refined plan
    session
        .send_event(Event {
            id: planning_session.plan_id.clone(),
            msg: EventMsg::PlanProposed(proposed_plan),
        })
        .await;

    Ok(())
}

async fn call_planner_model(
    client: &ModelClient,
    conversation: Vec<ResponseItem>,
) -> Result<String> {
    debug!("Calling planner model with {} messages", conversation.len());

    let prompt = Prompt {
        input: conversation,
        tools: vec![], // Planner has no tools during planning phase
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
            ResponseEvent::OutputItemDone(item) => {
                if let ResponseItem::Message { content, .. } = item {
                    for piece in content {
                        match piece {
                            ContentItem::OutputText { text } | ContentItem::InputText { text } => {
                                accumulated_text.push_str(&text);
                            }
                            ContentItem::InputImage { .. } => {}
                        }
                    }
                }
            }
            ResponseEvent::Created => {
                // Ignore
            }
            ResponseEvent::ReasoningSummaryDelta(_)
            | ResponseEvent::ReasoningContentDelta(_)
            | ResponseEvent::ReasoningSummaryPartAdded => {
                // Reasoning is useful for planner - could be logged
                // but don't include in final plan output
            }
            ResponseEvent::WebSearchCallBegin { .. } => {
                warn!("Planner attempted web search - should not be allowed");
            }
            ResponseEvent::RateLimits(_) => {
                // Ignore
            }
        }
    }

    if accumulated_text.is_empty() {
        Err(anyhow::anyhow!("Planner returned empty response"))
    } else {
        Ok(accumulated_text)
    }
}

fn parse_plan_from_response(
    _response: &str,
    plan_id: &str,
    task_description: &str,
    iteration: u8,
) -> Result<PlanProposedEvent> {
    debug!("Parsing plan from response (iteration {})", iteration);

    let mut steps = Vec::new();
    let mut risks = Vec::new();
    let mut estimated_duration = None;

    // Simple line-by-line parser for markdown format
    for line in _response.lines() {
        let trimmed = line.trim();

        // Match step headers: "### Step N:"
        if trimmed.starts_with("###") {
            if let Some(step_num) = extract_step_number(trimmed) {
                steps.push(PlanStep {
                    id: format!("step-{step_num}"),
                    description: trimmed.trim_start_matches('#').trim().to_string(),
                    step_type: extract_step_type(trimmed),
                    estimated_complexity: Complexity::Moderate,
                    dependencies: vec![],
                    validation_criteria: vec![],
                });
            }
        }

        // Extract duration
        if trimmed.contains("Total:") || trimmed.contains("Estimated:") {
            if let Some(after_colon) = trimmed.split(':').nth(1) {
                estimated_duration = Some(after_colon.trim().to_string());
            }
        }

        // Extract risks
        if trimmed.starts_with("- **Risk:") || trimmed.starts_with("**Risk:") {
            let risk = trimmed
                .replace("- **Risk:**", "")
                .replace("**Risk:**", "")
                .trim()
                .to_string();
            if !risk.is_empty() {
                risks.push(risk);
            }
        }
    }

    // Fallback if no steps
    if steps.is_empty() {
        warn!("No steps parsed, using fallback");
        steps.push(PlanStep {
            id: "step-1".to_string(),
            description: task_description.to_string(),
            step_type: StepType::Implement,
            estimated_complexity: Complexity::Moderate,
            dependencies: vec![],
            validation_criteria: vec![],
        });
    }

    Ok(PlanProposedEvent {
        plan_id: plan_id.to_string(),
        task_description: task_description.to_string(),
        steps,
        estimated_duration,
        risks,
        iteration,
    })
}

fn extract_step_number(line: &str) -> Option<usize> {
    let after_hash = line.trim_start_matches('#').trim();

    // "Step 1:" pattern
    if let Some(after_step) = after_hash.strip_prefix("Step") {
        let num = after_step
            .trim()
            .chars()
            .take_while(|c| c.is_numeric())
            .collect::<String>();
        return num.parse::<usize>().ok();
    }

    // "1." pattern
    if let Some(num_part) = after_hash.split('.').next() {
        if let Ok(n) = num_part.trim().parse::<usize>() {
            return Some(n);
        }
    }

    None
}

fn extract_step_type(line: &str) -> StepType {
    let upper = line.to_uppercase();

    if upper.contains("RESEARCH") {
        StepType::Research
    } else if upper.contains("DESIGN") {
        StepType::Design
    } else if upper.contains("TEST") {
        StepType::Test
    } else if upper.contains("REFACTOR") {
        StepType::Refactor
    } else if upper.contains("DOCUMENT") {
        StepType::Document
    } else {
        StepType::Implement
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_planner_prompt_loads() {
        let prompt = DEFAULT_PLANNER_PROMPT;
        assert!(!prompt.is_empty());
        assert!(prompt.contains("Planner"));
    }

    #[test]
    fn test_planning_session_initialization() {
        let session = PlanningSession::new("Test task".to_string());
        assert_eq!(session.iteration, 0);
        assert_eq!(session.task_description, "Test task");
        assert!(session.current_plan.is_none());
        assert!(!session.plan_id.is_empty());
    }

    #[test]
    fn test_parse_placeholder_plan() {
        let response = "Mock response";
        let result = parse_plan_from_response(response, "plan-123", "Test task", 1);
        assert!(result.is_ok());
        let plan = result.unwrap();
        assert_eq!(plan.plan_id, "plan-123");
        assert_eq!(plan.iteration, 1);
        assert!(!plan.steps.is_empty());
    }
}
