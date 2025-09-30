//! Session-wide mutable state.

use std::collections::HashSet;

use codex_protocol::models::ResponseItem;

use crate::conversation_history::ConversationHistory;
use crate::planner::PlanningSession;
use crate::protocol::RateLimitSnapshot;
use crate::protocol::TokenUsage;
use crate::protocol::TokenUsageInfo;

/// Persistent, session-scoped state previously stored directly on `Session`.
#[derive(Default)]
pub(crate) struct SessionState {
    pub(crate) approved_commands: HashSet<Vec<String>>,
    pub(crate) history: ConversationHistory,
    pub(crate) token_info: Option<TokenUsageInfo>,
    pub(crate) latest_rate_limits: Option<RateLimitSnapshot>,
    /// Active planning session awaiting approval
    pub(crate) active_planning_session: Option<PlanningSession>,
    /// Pending task completion awaiting critic approval
    pub(crate) pending_critic_approval: Option<PendingCriticApproval>,
    /// Active plan execution state
    pub(crate) active_plan_execution: Option<ActivePlanExecution>,
    /// Map from task submission ID to plan ID (for tracking plan steps)
    pub(crate) task_to_plan_map: std::collections::HashMap<String, String>,
}

/// State for an executing plan
#[derive(Debug, Clone)]
pub(crate) struct ActivePlanExecution {
    pub plan_id: String,
    pub remaining_steps: Vec<crate::protocol::PlanStep>,
    pub completed_steps: Vec<String>,
}

/// Information about a task awaiting critic approval before completion
#[derive(Debug, Clone)]
pub(crate) struct PendingCriticApproval {
    pub sub_id: String,
    pub last_agent_message: Option<String>,
}

impl SessionState {
    /// Create a new session state mirroring previous `State::default()` semantics.
    pub(crate) fn new() -> Self {
        Self {
            history: ConversationHistory::new(),
            ..Default::default()
        }
    }

    // History helpers
    pub(crate) fn record_items<I>(&mut self, items: I)
    where
        I: IntoIterator,
        I::Item: std::ops::Deref<Target = ResponseItem>,
    {
        self.history.record_items(items)
    }

    pub(crate) fn history_snapshot(&self) -> Vec<ResponseItem> {
        self.history.contents()
    }

    pub(crate) fn replace_history(&mut self, items: Vec<ResponseItem>) {
        self.history.replace(items);
    }

    // Approved command helpers
    pub(crate) fn add_approved_command(&mut self, cmd: Vec<String>) {
        self.approved_commands.insert(cmd);
    }

    pub(crate) fn approved_commands_ref(&self) -> &HashSet<Vec<String>> {
        &self.approved_commands
    }

    // Token/rate limit helpers
    pub(crate) fn update_token_info_from_usage(
        &mut self,
        usage: &TokenUsage,
        model_context_window: Option<u64>,
    ) {
        self.token_info = TokenUsageInfo::new_or_append(
            &self.token_info,
            &Some(usage.clone()),
            model_context_window,
        );
    }

    pub(crate) fn set_rate_limits(&mut self, snapshot: RateLimitSnapshot) {
        self.latest_rate_limits = Some(snapshot);
    }

    pub(crate) fn token_info_and_rate_limits(
        &self,
    ) -> (Option<TokenUsageInfo>, Option<RateLimitSnapshot>) {
        (self.token_info.clone(), self.latest_rate_limits.clone())
    }

    // Pending input/approval moved to TurnState.
}
