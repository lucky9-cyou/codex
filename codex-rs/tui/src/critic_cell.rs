//! Widget for displaying critic review findings and intervention UI.

use codex_core::protocol::CriticReviewCompleteEvent;
use codex_core::protocol::CriticSeverity;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Padding;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;
use ratatui::widgets::Wrap;

#[derive(Debug, Clone)]
pub(crate) struct CriticCell {
    pub(crate) findings: String,
    pub(crate) severity: Option<CriticSeverity>,
    pub(crate) requires_intervention: bool,
    pub(crate) approved: bool,
}

impl CriticCell {
    pub(crate) fn new(review: CriticReviewCompleteEvent) -> Self {
        Self {
            findings: review.findings,
            severity: review.severity,
            requires_intervention: review.requires_intervention,
            approved: false,
        }
    }

    pub(crate) fn from_intervention(findings: String, severity: CriticSeverity) -> Self {
        Self {
            findings,
            severity: Some(severity),
            requires_intervention: true,
            approved: false,
        }
    }

    pub(crate) fn approve(&mut self) {
        self.approved = true;
    }

    pub(crate) fn is_pending_intervention(&self) -> bool {
        self.requires_intervention && !self.approved
    }

    pub(crate) fn render(&self, area: Rect, buf: &mut Buffer) {
        let (icon, color, title_suffix) = match self.severity {
            Some(CriticSeverity::P0) => ("🚨", Color::Red, " - P0 CRITICAL"),
            Some(CriticSeverity::P1) => ("⚠️", Color::Yellow, " - P1 HIGH"),
            Some(CriticSeverity::P2) => ("ℹ️", Color::Blue, " - P2 MEDIUM"),
            Some(CriticSeverity::P3) => ("💡", Color::Gray, " - P3 LOW"),
            None => ("✓", Color::Green, ""),
        };

        let title = if self.requires_intervention && !self.approved {
            format!("{icon} Critic Review{title_suffix} - APPROVAL REQUIRED")
        } else if self.approved {
            format!("{icon} Critic Review{title_suffix} - Approved")
        } else {
            format!("{icon} Critic Review{title_suffix}")
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(color)
            .title(title)
            .padding(Padding::horizontal(1));

        let inner = block.inner(area);
        block.render(area, buf);

        let mut lines = vec![];

        // Add findings
        for line in self.findings.lines() {
            lines.push(Line::from(line.to_string()));
        }

        // Add approval buttons if intervention needed
        if self.requires_intervention && !self.approved {
            lines.push("".into());
            lines.push(Line::from(vec![
                "[C]".green().bold(),
                "ontinue Anyway  ".into(),
                "[A]".red().bold(),
                "bort  ".into(),
                "[F]".yellow().bold(),
                "ix & Retry".into(),
            ]));
        }

        let paragraph = Paragraph::new(lines).wrap(Wrap { trim: true });
        paragraph.render(inner, buf);
    }
}

// Implement HistoryCell so CriticCell can be added to transcript
impl crate::history_cell::HistoryCell for CriticCell {
    fn display_lines(&self, _width: u16) -> Vec<Line<'static>> {
        let mut lines = vec![];

        let (icon, severity_text) = match self.severity {
            Some(CriticSeverity::P0) => ("🚨", " P0".red().bold()),
            Some(CriticSeverity::P1) => ("⚠️", " P1".yellow()),
            Some(CriticSeverity::P2) => ("ℹ️", " P2".blue()),
            Some(CriticSeverity::P3) => ("💡", " P3".dim()),
            None => ("✓", " OK".green()),
        };

        let status = if self.approved {
            " - Approved".green()
        } else if self.requires_intervention {
            " - NEEDS APPROVAL".yellow().bold()
        } else {
            "".into()
        };

        lines.push(Line::from(vec![
            format!("{icon} Critic:").bold(),
            severity_text,
            status,
        ]));

        // Add findings (first 3 lines max for transcript)
        for (idx, line) in self.findings.lines().take(3).enumerate() {
            if idx == 0 {
                lines.push(Line::from(vec!["  └ ".dim(), line.to_owned().into()]));
            } else {
                lines.push(Line::from(vec!["    ".into(), line.to_owned().into()]));
            }
        }

        if self.findings.lines().count() > 3 {
            lines.push(Line::from("    ...".dim()));
        }

        lines
    }
}
