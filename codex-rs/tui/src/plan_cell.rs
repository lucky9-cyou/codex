//! Widget for displaying proposed plans and handling approval.

use codex_core::protocol::Complexity;
use codex_core::protocol::PlanProposedEvent;
use codex_core::protocol::StepType;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Padding;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PlanApprovalState {
    Pending,
    Approved,
    Rejected,
    Executing {
        current_step: usize,
        total_steps: usize,
    },
    Complete {
        succeeded: usize,
        failed: usize,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct PlanCell {
    pub(crate) plan: PlanProposedEvent,
    pub(crate) approval_state: PlanApprovalState,
}

impl PlanCell {
    pub(crate) fn new(plan: PlanProposedEvent) -> Self {
        Self {
            plan,
            approval_state: PlanApprovalState::Pending,
        }
    }

    pub(crate) fn approve(&mut self) {
        self.approval_state = PlanApprovalState::Approved;
    }

    pub(crate) fn reject(&mut self) {
        self.approval_state = PlanApprovalState::Rejected;
    }

    pub(crate) fn start_executing(&mut self) {
        self.approval_state = PlanApprovalState::Executing {
            current_step: 1,
            total_steps: self.plan.steps.len(),
        };
    }

    pub(crate) fn update_progress(&mut self, current_step: usize) {
        if let PlanApprovalState::Executing { total_steps, .. } = self.approval_state {
            self.approval_state = PlanApprovalState::Executing {
                current_step,
                total_steps,
            };
        }
    }

    pub(crate) fn is_pending(&self) -> bool {
        matches!(self.approval_state, PlanApprovalState::Pending)
    }

    /// Calculate the desired height for rendering this plan cell
    pub(crate) fn desired_height(&self) -> u16 {
        // Base: title (1) + padding (2) + task line (1) + blank (1) + summary lines (2-3) + blank (1)
        let mut height = 8u16;

        // Add height for each step (1 line per step, +1 if dependencies)
        for step in &self.plan.steps {
            height += 1;
            if !step.dependencies.is_empty() {
                height += 1;
            }
        }

        // Add height for risks if present
        if !self.plan.risks.is_empty() {
            height += 2; // "Risks:" header + blank
            height += self.plan.risks.len() as u16;
        }

        // Add height for approval buttons if pending (2 lines)
        // Always reserve this space to keep viewport stable during state transitions
        height += 2;

        height
    }

    pub(crate) fn render(&self, area: Rect, buf: &mut Buffer) {
        let (title, border_color) = match &self.approval_state {
            PlanApprovalState::Pending => (
                format!(
                    "📋 Plan (Iteration {}) - Awaiting Approval",
                    self.plan.iteration
                ),
                ratatui::style::Color::Cyan,
            ),
            PlanApprovalState::Approved => (
                "📋 Plan - Approved".to_string(),
                ratatui::style::Color::Green,
            ),
            PlanApprovalState::Rejected => {
                ("📋 Plan - Rejected".to_string(), ratatui::style::Color::Red)
            }
            PlanApprovalState::Executing {
                current_step,
                total_steps,
            } => (
                format!("📋 Plan - Executing Step {current_step}/{total_steps}"),
                ratatui::style::Color::Yellow,
            ),
            PlanApprovalState::Complete { succeeded, failed } => (
                format!("📋 Plan - Complete ({succeeded} succeeded, {failed} failed)"),
                if *failed == 0 {
                    ratatui::style::Color::Green
                } else {
                    ratatui::style::Color::Yellow
                },
            ),
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(border_color)
            .title(title)
            .padding(Padding::horizontal(1));

        let inner = block.inner(area);
        block.render(area, buf);

        // Build content lines
        let mut lines = vec![];

        // Task description
        lines.push(Line::from(vec![
            "Task: ".bold(),
            self.plan.task_description.clone().into(),
        ]));
        lines.push("".into());

        // Summary
        lines.push(Line::from(vec![
            "Steps: ".bold(),
            format!("{}", self.plan.steps.len()).into(),
        ]));

        if let Some(ref duration) = self.plan.estimated_duration {
            lines.push(Line::from(vec![
                "Estimated: ".bold(),
                duration.clone().into(),
            ]));
        }
        lines.push("".into());

        // Steps
        for (idx, step) in self.plan.steps.iter().enumerate() {
            let step_prefix = format!("{}. ", idx + 1);
            let step_type_str = format!("[{:?}] ", step.step_type).cyan();
            let complexity_indicator = complexity_icon(&step.estimated_complexity);

            // Highlight current step when executing
            let step_marker = if matches!(&self.approval_state, PlanApprovalState::Executing { current_step, .. } if *current_step == idx + 1)
            {
                "➤ ".yellow().bold()
            } else {
                "  ".into()
            };

            lines.push(Line::from(vec![
                step_marker,
                step_prefix.dim(),
                step_type_str,
                complexity_indicator,
                " ".into(),
                step.description.clone().into(),
            ]));

            // Show dependencies if any
            if !step.dependencies.is_empty() {
                lines.push(Line::from(vec![
                    "   Depends on: ".dim(),
                    step.dependencies.join(", ").dim(),
                ]));
            }
        }

        // Risks
        if !self.plan.risks.is_empty() {
            lines.push("".into());
            lines.push(Line::from("Risks:".bold().red()));
            for risk in &self.plan.risks {
                lines.push(Line::from(vec!["  ⚠ ".red(), risk.clone().into()]));
            }
        }

        // Approval hint
        if matches!(self.approval_state, PlanApprovalState::Pending) {
            lines.push("".into());
            lines.push(Line::from(vec![
                "[A]".green().bold(),
                "pprove  ".into(),
                "[R]".yellow().bold(),
                "equest Changes  ".into(),
                "[X]".red().bold(),
                " Reject".into(),
            ]));
        }

        let paragraph = Paragraph::new(lines);
        paragraph.render(inner, buf);
    }
}

// Implement HistoryCell so PlanCell can be added to transcript
impl crate::history_cell::HistoryCell for PlanCell {
    fn display_lines(&self, _width: u16) -> Vec<Line<'static>> {
        // Simplified display for transcript
        let mut lines = vec![];

        let status = match &self.approval_state {
            PlanApprovalState::Pending => "Awaiting Approval".yellow(),
            PlanApprovalState::Approved => "Approved".green(),
            PlanApprovalState::Rejected => "Rejected".red(),
            PlanApprovalState::Executing {
                current_step,
                total_steps,
            } => format!("Executing ({current_step}/{total_steps})").yellow(),
            PlanApprovalState::Complete { succeeded, failed } => {
                if *failed == 0 {
                    format!("Complete ({succeeded} succeeded)").green()
                } else {
                    format!("Complete ({succeeded} succeeded, {failed} failed)").yellow()
                }
            }
        };

        lines.push(Line::from(vec![
            "📋 Plan: ".bold(),
            self.plan.task_description.to_owned().into(),
            " - ".dim(),
            status,
        ]));

        for (idx, step) in self.plan.steps.iter().enumerate() {
            lines.push(Line::from(vec![
                format!("  {}. ", idx + 1).dim(),
                format!("[{:?}] ", step.step_type).cyan(),
                step.description.to_owned().into(),
            ]));
        }

        lines
    }
}

fn complexity_icon(complexity: &Complexity) -> ratatui::text::Span<'static> {
    match complexity {
        Complexity::Trivial => "⚡".into(),
        Complexity::Simple => "●".green(),
        Complexity::Moderate => "●●".yellow(),
        Complexity::Complex => "●●●".red(),
        Complexity::VeryComplex => "●●●●".red().bold(),
    }
}

fn _step_type_color(step_type: &StepType) -> ratatui::style::Color {
    match step_type {
        StepType::Research => ratatui::style::Color::Blue,
        StepType::Design => ratatui::style::Color::Magenta,
        StepType::Implement => ratatui::style::Color::Green,
        StepType::Test => ratatui::style::Color::Yellow,
        StepType::Refactor => ratatui::style::Color::Cyan,
        StepType::Document => ratatui::style::Color::Gray,
    }
}
