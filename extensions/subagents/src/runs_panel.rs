//! The runs tab of `/agents`: running and recent runs, their output, and cancel.

use pi_ext_sdk::prelude::*;

use std::cell::Cell;

use crate::render::detail_lines;
use crate::runs::{Run, first_line, format_duration};
use crate::ui::paint::{Paint, window_lines};

/// Detail rows before the first render reports the real height.
const DETAIL_HEIGHT: usize = 30;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunsView {
    pub selected: usize,
    pub detail: Option<String>,
    pub scroll: usize,
    /// The detail rows of the last render, so paging moves one screen.
    page: Cell<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Redraw,
    Close,
    Cancel(String),
}

impl RunsView {
    pub fn key(&mut self, key: &Key, runs: &[Run]) -> Action {
        if self.detail.is_some() {
            return self.detail_key(key, runs);
        }
        if key.is_cancel() {
            return Action::Close;
        }
        let last = runs.len().saturating_sub(1);
        if key.is("up") || key.is("k") {
            self.selected = self.selected.saturating_sub(1);
        } else if key.is("down") || key.is("j") {
            self.selected = (self.selected + 1).min(last);
        } else if key.is("enter") || key.is("right") {
            if let Some(run) = runs.get(self.selected) {
                self.detail = Some(run.id.clone());
                self.scroll = 0;
            }
        } else if (key.is("c") || key.is("x"))
            && let Some(run) = runs.get(self.selected).filter(|r| r.status.is_active())
        {
            return Action::Cancel(run.id.clone());
        }
        Action::Redraw
    }

    fn page(&self) -> usize {
        match self.page.get() {
            0 => DETAIL_HEIGHT,
            rows => rows,
        }
    }

    fn detail_key(&mut self, key: &Key, runs: &[Run]) -> Action {
        let id = self.detail.clone().unwrap_or_default();
        let total = runs
            .iter()
            .find(|r| r.id == id)
            .map_or(0, |r| detail_lines(r).len());
        let page = self.page();
        let max_scroll = total.saturating_sub(page);
        if key.is("escape") || key.is("left") || key.is("backspace") || key.is("q") {
            self.detail = None;
        } else if key.is("ctrl+c") {
            return Action::Close;
        } else if key.is("up") || key.is("k") {
            self.scroll = self.scroll.saturating_sub(1);
        } else if key.is("down") || key.is("j") {
            self.scroll = (self.scroll + 1).min(max_scroll);
        } else if key.is("pageup") {
            self.scroll = self.scroll.saturating_sub(page);
        } else if key.is("pagedown") || key.is("space") {
            self.scroll = (self.scroll + page).min(max_scroll);
        } else if key.is("home") {
            self.scroll = 0;
        } else if key.is("end") || key.is("g") {
            self.scroll = max_scroll;
        } else if key.is("c") || key.is("x") {
            return Action::Cancel(id);
        }
        Action::Redraw
    }

    /// The tab body in `rows` lines: the run list around the selection, or one run's detail.
    pub fn render(&self, runs: &[Run], paint: &Paint, width: usize, rows: usize) -> Vec<String> {
        let fit = |line: String| style::truncate(&line, width);
        let rows = rows.max(3);
        if let Some(run) = self
            .detail
            .as_ref()
            .and_then(|id| runs.iter().find(|r| &r.id == id))
        {
            let mut lines = vec![fit(style::bold(&format!("Run {}", run.id)))];
            let body = detail_lines(run);
            // One row for the title and one for the position line.
            let page = rows.saturating_sub(2).max(1);
            self.page.set(page);
            let start = self.scroll.min(body.len().saturating_sub(page));
            let end = (start + page).min(body.len());
            lines.extend(body[start..end].iter().cloned().map(fit));
            if body.len() > page {
                lines.push(fit(paint.muted(&format!(
                    "  lines {}-{end} of {}",
                    start + 1,
                    body.len()
                ))));
            }
            return lines;
        }
        if runs.is_empty() {
            return vec![fit(paint.muted("  No runs yet."))];
        }
        let selected = self.selected.min(runs.len() - 1);
        let lines: Vec<String> = runs
            .iter()
            .enumerate()
            .map(|(i, run)| {
                let mode = if run.background { "bg" } else { "fg" };
                let text = format!(
                    "{} {} {mode} {:<9} {:>6}  {}",
                    run.status.glyph(),
                    run.id,
                    run.status.as_str(),
                    format_duration(run.elapsed()),
                    first_line(&run.label(), 80)
                );
                fit(paint.row(&text, i == selected, width))
            })
            .collect();
        window_lines(
            paint,
            &lines,
            selected,
            rows,
            (selected + 1, runs.len()),
            |_| None,
        )
    }
}
