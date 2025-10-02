//! Execute approved plans step-by-step with critic review.

use crate::codex::Session;
use crate::codex::TurnContext;
use crate::config::Config;
use crate::protocol::BackgroundEventEvent;
use crate::protocol::Event;
use crate::protocol::EventMsg;
use crate::protocol::InputItem;
use crate::protocol::PlanApprovedEvent;
use crate::protocol::PlanExecutionCompleteEvent;
use crate::protocol::PlanProposedEvent;
use crate::protocol::PlanStepCompleteEvent;
use crate::tasks::RegularTask;
use std::sync::Arc;
use tracing::info;

/// Execute an approved plan step-by-step.
///
/// For each step:
/// 1. Check dependencies are satisfied
/// 2. Spawn coding task with step description
/// 3. Wait for task completion
/// 4. Critic reviews (via existing hook)
/// 5. Emit PlanStepComplete
/// 6. Move to next step
pub(crate) async fn execute_plan(
    session: Arc<Session>,
    config: Arc<Config>,
    turn_context: Arc<TurnContext>,
    plan: PlanProposedEvent,
) {
    info!(plan_id = %plan.plan_id, steps = plan.steps.len(), "Starting plan execution");

    // Store plan execution state
    session
        .store_plan_execution_state(plan.plan_id.clone(), plan.steps.clone())
        .await;

    // Emit plan approved event
    session
        .send_event(Event {
            id: plan.plan_id.clone(),
            msg: EventMsg::PlanApproved(PlanApprovedEvent {
                plan_id: plan.plan_id.clone(),
            }),
        })
        .await;

    // Execute first step (rest will be executed by on_plan_step_complete callback)
    execute_next_step_if_ready(session, config, turn_context, &plan.plan_id).await;
}

/// Execute the next ready step from active plan.
async fn execute_next_step_if_ready(
    session: Arc<Session>,
    config: Arc<Config>,
    turn_context: Arc<TurnContext>,
    plan_id: &str,
) {
    let execution_state = session.get_plan_execution_state(plan_id).await;

    let Some(state) = execution_state else {
        info!(plan_id, "No active plan execution found");
        return;
    };

    // Find next step that has all dependencies satisfied
    let next_step = state.remaining_steps.iter().find(|step| {
        !state.completed_steps.contains(&step.id)
            && step
                .dependencies
                .iter()
                .all(|dep| state.completed_steps.contains(dep))
    });

    let Some(step) = next_step.cloned() else {
        // No more executable steps - plan complete
        finish_plan_execution(session, &state).await;
        return;
    };

    info!(step_id = %step.id, "Executing step: {}", step.description);

    let total_steps = state.remaining_steps.len();
    let completed_count = state.completed_steps.len();
    let step_number = step
        .id
        .strip_prefix("step-")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(completed_count + 1);

    let dependencies = if step.dependencies.is_empty() {
        "None".to_string()
    } else {
        step.dependencies.join(", ")
    };

    let validation_details = if step.validation_criteria.is_empty() {
        "- Follow up with appropriate tests or manual checks".to_string()
    } else {
        step.validation_criteria
            .iter()
            .map(|c| format!("- {c}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    // Generate unique submission ID for this step
    let step_sub_id = format!("{}-{}", state.plan_id, step.id);

    let background_message = format!(
        "▶️ Executing plan step {step_number}/{total_steps}: {desc}\nType: {step_type:?}  ·  Complexity: {complexity:?}\nDependencies: {dependencies}\n{validation_header}\n{validation_details}",
        desc = step.description,
        step_type = step.step_type,
        complexity = step.estimated_complexity,
        validation_header = if step.validation_criteria.is_empty() {
            "Validation guidance:".to_string()
        } else {
            "Validation steps:".to_string()
        }
    );

    session
        .send_event(Event {
            id: step_sub_id.clone(),
            msg: EventMsg::BackgroundEvent(BackgroundEventEvent {
                message: background_message,
            }),
        })
        .await;

    // Build input for this step
    let step_description = format!(
        "# Plan Step {step_number}/{total_steps}: {desc}\n\nType: {step_type:?}\nComplexity: {complexity:?}\nDependencies: {dependencies}\n\n## Instructions\n{desc}\n\n## Validation\n{validation_details}",
        desc = step.description,
        step_type = step.step_type,
        complexity = step.estimated_complexity,
        validation_details = validation_details,
    );

    let step_input = vec![InputItem::Text {
        text: step_description,
    }];

    // Track that this task is part of the plan
    session
        .map_task_to_plan(step_sub_id.clone(), state.plan_id.clone())
        .await;

    // Spawn task for this step
    // When this step completes, on_task_finished will call on_plan_step_complete
    session
        .spawn_task(
            Arc::clone(&turn_context),
            config.critic_agent.clone(),
            step_sub_id,
            step_input,
            RegularTask,
        )
        .await;
}

/// Called when a plan step completes - triggers next step execution.
#[allow(dead_code)]
pub(crate) async fn on_plan_step_complete(
    session: Arc<Session>,
    config: Arc<Config>,
    turn_context: Arc<TurnContext>,
    plan_id: String,
    step_id: String,
    success: bool,
) {
    info!(plan_id = %plan_id, step_id = %step_id, success, "Plan step complete");

    // Update execution state
    session.mark_step_complete(&plan_id, &step_id).await;

    // Emit step completion event
    let step_event_id = format!("{plan_id}-{step_id}");

    session
        .send_event(Event {
            id: step_event_id.clone(),
            msg: EventMsg::PlanStepComplete(PlanStepCompleteEvent {
                plan_id: plan_id.clone(),
                step_id: step_id.clone(),
                success,
            }),
        })
        .await;

    let completion_message = if success {
        format!(
            "✅ Plan step {step_id} completed successfully. Proceeding to next step.",
        )
    } else {
        format!(
            "⚠️ Plan step {step_id} failed. Review critic findings before continuing.",
        )
    };

    session
        .send_event(Event {
            id: step_event_id,
            msg: EventMsg::BackgroundEvent(BackgroundEventEvent {
                message: completion_message,
            }),
        })
        .await;

    // Execute next step
    execute_next_step_if_ready(session, config, turn_context, &plan_id).await;
}

async fn finish_plan_execution(session: Arc<Session>, state: &crate::state::ActivePlanExecution) {
    let failed = state.remaining_steps.len() - state.completed_steps.len();

    info!(
        plan_id = %state.plan_id,
        completed = state.completed_steps.len(),
        failed = failed,
        "Plan execution finished"
    );

    session
        .send_event(Event {
            id: state.plan_id.clone(),
            msg: EventMsg::PlanExecutionComplete(PlanExecutionCompleteEvent {
                plan_id: state.plan_id.clone(),
                steps_completed: state.completed_steps.len(),
                steps_failed: failed,
            }),
        })
        .await;

    // Clear plan execution state
    session.clear_plan_execution(&state.plan_id).await;
}
