//! Unit tests of the panel: list badges, the form, pickers, and the file flows.

use std::path::{Path, PathBuf};

use pi_ext_sdk::{Key, style};
use serde_json::json;

use super::draft::Field;
use super::paint::Paint;
use super::picker::Item;
use super::state::{Effect, Focus, Setup, State, Tab};
use super::view;
use crate::registry::Layers;

pub struct Fixture {
    _root: pi_ext_e2e::TempDir,
    pub global: PathBuf,
    pub project: PathBuf,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A global reviewer, a project override of explore, and a plugin agent with its state file.
pub fn fixture() -> Fixture {
    let root = pi_ext_e2e::TempDir::new().unwrap();
    let base = root.path().join("agent");
    let global = base.join("ext/subagents/agents");
    let project = root.path().join("work/.pi/ext/subagents/agents");
    write(
        &global.join("reviewer.md"),
        "---\nname: reviewer\ndescription: Reviews diffs.\ntools: read, grep\nmodel: openai/gpt-5\nexposure: deferred\n---\nReview the diff.\n",
    );
    write(
        &project.join("explore.md"),
        "---\nname: explore\nthinking: high\n---\n",
    );
    write(
        &global.join("fmt-rev.md"),
        "---\nname: fmt-rev\ndescription: Formats code.\n---\nFormat.\n",
    );
    let state = json!({ "plugins": { "fmt@market": { "plugin": "fmt", "files": [global.join("fmt-rev.md")] } } });
    write(
        &base.join("ext/claude-marketplace/state.json"),
        &state.to_string(),
    );
    Fixture {
        _root: root,
        global,
        project,
    }
}

pub fn state(f: &Fixture) -> State {
    let tools = ["read", "grep", "find", "ls", "bash", "edit", "write"];
    State::new(Setup {
        layers: Layers {
            global: f.global.clone(),
            project: Some(f.project.clone()),
            shared_global: f._root.path().join("agent/agents"),
            shared_project: Some(f._root.path().join("work/.pi/agents")),
            packages: Vec::new(),
        },
        models: [
            "anthropic/claude-sonnet-4-6",
            "anthropic/claude-haiku-4-5",
            "openai/gpt-5",
        ]
        .map(|m| Item::new(m, ""))
        .to_vec(),
        tools: tools.map(|t| Item::new(t, "")).to_vec(),
        advertise: true,
        context_entries: false,
        background: false,
        files: crate::ui::settings::Files::default(),
    })
}

fn keys_with(state: &mut State, keys: &[Key], runs: &[crate::runs::Run]) {
    for key in keys {
        state.key(key, runs);
    }
}

pub fn keys(state: &mut State, keys: &[Key]) -> Effect {
    let mut last = Effect::None;
    for key in keys {
        last = state.key(key, &[]);
    }
    last
}

pub fn typed(state: &mut State, text: &str) {
    for c in text.chars() {
        state.key(&Key::Char(c), &[]);
    }
}

pub fn screen(state: &State, width: usize) -> String {
    let lines = view::render(state, &Paint::default(), &[], width, 40);
    lines
        .iter()
        .map(|l| style::strip(l))
        .collect::<Vec<_>>()
        .join("\n")
}

fn select(state: &mut State, name: &str) {
    state.row = state
        .visible()
        .iter()
        .position(|&i| state.entries[i].def.name == name)
        .unwrap();
    state.sync();
}

fn field(state: &mut State, field: Field) {
    state.focus = Focus::Form;
    state.field = super::draft::FIELDS
        .iter()
        .position(|f| *f == field)
        .unwrap();
}

#[test]
fn list_shows_badges_overrides_model_and_exposure() {
    let f = fixture();
    let s = state(&f);
    let text = screen(&s, 140);
    let row = |name: &str| {
        text.lines()
            .find(|l| l.contains(&format!(" {name} ")))
            .unwrap()
            .to_owned()
    };
    assert!(row("explore").contains("built-in   ✎ project"), "{text}");
    assert!(
        row("build").contains("built-in") && !row("build").contains('✎'),
        "{text}"
    );
    assert!(
        row("reviewer").contains("global") && row("reviewer").contains("gpt-5 · deferred"),
        "{text}"
    );
    assert!(row("fmt-rev").contains("plugin fmt"), "{text}");
    assert!(
        text.contains("+ New agent") && text.contains("[Agents (6)]"),
        "{text}"
    );
    assert!(text.contains("Layers       built-in → project"), "{text}");
    assert!(text.contains("n new") && text.contains("q close"), "{text}");
    let narrow = screen(&s, 60);
    assert!(
        narrow.contains("Description") && narrow.contains("explore"),
        "{narrow}"
    );
}

#[test]
fn tabs_fill_the_panel_and_narrow_forms_use_the_list_space() {
    let f = fixture();
    let mut s = state(&f);
    for width in [48, 132] {
        for tab in [Tab::Agents, Tab::Runs, Tab::Settings] {
            s.tab = tab;
            let lines = view::render(&s, &Paint::default(), &[], width, 38);
            assert_eq!(lines.len(), 38);
            assert!(style::strip(&lines[0]).contains("Subagents"));
        }
    }
    let run = crate::runs::Run::new("sa1", "explore", "Check files", true);
    for width in [24, 42] {
        let lines = view::render(&s, &Paint::default(), std::slice::from_ref(&run), width, 21);
        assert!(style::strip(&lines[0]).contains("[Settings]"), "{lines:?}");
    }
    s.tab = Tab::Agents;
    keys(&mut s, &[Key::Enter]);
    let lines = view::render(&s, &Paint::default(), &[], 48, 21);
    let text = style::strip(&lines.join("\n"));
    assert!(text.contains("Name") && text.contains("Prompt "), "{text}");
    assert!(!text.contains("+ New agent"), "{text}");
    keys(&mut s, &[Key::Escape]);
    assert!(screen(&s, 48).contains("+ New agent"));
}

#[test]
fn form_edits_fields_and_saves_only_changes() {
    let f = fixture();
    let mut s = state(&f);
    select(&mut s, "reviewer");
    field(&mut s, Field::Description);
    keys(&mut s, &[Key::Enter, Key::Ctrl('u')]);
    typed(&mut s, "Reviews diffs and lists bugs.");
    keys(&mut s, &[Key::Enter]);
    field(&mut s, Field::Thinking);
    keys(&mut s, &[Key::Right, Key::Right]);
    field(&mut s, Field::MaxTurns);
    keys(&mut s, &[Key::Enter]);
    typed(&mut s, "12");
    keys(&mut s, &[Key::Enter]);
    assert!(s.dirty());
    assert!(screen(&s, 140).contains("● unsaved"));
    keys(&mut s, &[Key::Char('s')]);
    assert!(!s.dirty(), "{:?}", s.message);
    let names: Vec<String> = std::fs::read_dir(&f.global)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().all(|n| n.ends_with(".md")),
        "no temp file stays: {names:?}"
    );
    let text = std::fs::read_to_string(f.global.join("reviewer.md")).unwrap();
    assert_eq!(
        text,
        "---\nname: reviewer\ndescription: Reviews diffs and lists bugs.\ntools: read, grep\nmodel: openai/gpt-5\nexposure: deferred\nthinking: minimal\nmaxTurns: 12\n---\n\nReview the diff.\n"
    );
}

#[test]
fn validation_blocks_the_save() {
    let f = fixture();
    let mut s = state(&f);
    select(&mut s, "reviewer");
    field(&mut s, Field::MaxTurns);
    keys(&mut s, &[Key::Enter]);
    typed(&mut s, "lots");
    keys(&mut s, &[Key::Enter]);
    assert!(s.message.as_ref().unwrap().1.contains("not a whole number"));
    keys(&mut s, &[Key::Char('s')]);
    assert!(
        s.message
            .as_ref()
            .unwrap()
            .1
            .starts_with("Not saved: Max turns")
    );
    field(&mut s, Field::Description);
    keys(&mut s, &[Key::Enter, Key::Ctrl('u'), Key::Enter]);
    assert!(screen(&s, 140).contains("✗ Description is empty"));
    let text = std::fs::read_to_string(f.global.join("reviewer.md")).unwrap();
    assert!(
        text.contains("description: Reviews diffs."),
        "the file is unchanged"
    );
}

#[test]
fn model_search_and_tool_toggles() {
    let f = fixture();
    let mut s = state(&f);
    select(&mut s, "reviewer");
    field(&mut s, Field::Model);
    keys(&mut s, &[Key::Enter]);
    typed(&mut s, "haiku");
    assert!(screen(&s, 140).contains("❯ anthropic/claude-haiku-4-5"));
    keys(&mut s, &[Key::Enter]);
    assert_eq!(
        s.draft.as_ref().unwrap().values.model.as_deref(),
        Some("anthropic/claude-haiku-4-5")
    );
    field(&mut s, Field::Tools);
    keys(&mut s, &[Key::Enter]);
    typed(&mut s, "bash");
    keys(&mut s, &[Key::Char(' '), Key::Escape]);
    assert!(screen(&s, 140).contains("[✓] bash"));
    keys(&mut s, &[Key::Enter]);
    let tools = s.draft.as_ref().unwrap().values.tools.clone();
    assert_eq!(
        tools,
        Some(vec!["read".into(), "grep".into(), "bash".into()])
    );
    keys(&mut s, &[Key::Enter, Key::Char(' '), Key::Enter]);
    assert_eq!(
        s.draft.as_ref().unwrap().values.tools,
        None,
        "the all row inherits every tool"
    );
    keys(&mut s, &[Key::Char('s')]);
    let text = std::fs::read_to_string(f.global.join("reviewer.md")).unwrap();
    assert!(
        text.contains("tools: all\nmodel: anthropic/claude-haiku-4-5\n"),
        "{text}"
    );
}

#[test]
fn builtin_save_asks_the_scope_and_leave_asks_to_save() {
    let f = fixture();
    let mut s = state(&f);
    select(&mut s, "build");
    field(&mut s, Field::Exposure);
    keys(&mut s, &[Key::Right, Key::Escape]);
    assert!(screen(&s, 140).contains("The agent has unsaved changes"));
    keys(&mut s, &[Key::Enter]);
    assert!(screen(&s, 140).contains("Save the build override to"));
    keys(&mut s, &[Key::Char('1')]);
    assert_eq!(s.focus, Focus::List, "the save continues to the list");
    let text = std::fs::read_to_string(f.global.join("build.md")).unwrap();
    assert_eq!(text, "---\nname: build\nexposure: direct\n---\n");
    select(&mut s, "build");
    assert!(s.selected().unwrap().override_scope().is_some());
}

#[test]
fn creates_from_a_template_copies_and_renames() {
    let f = fixture();
    let mut s = state(&f);
    keys(&mut s, &[Key::Char('n'), Key::Char('3')]);
    typed(&mut s, "Critic");
    keys(&mut s, &[Key::Enter, Key::Char('2')]);
    let critic = f.project.join("critic.md");
    let text = std::fs::read_to_string(&critic).unwrap();
    assert!(
        text.starts_with("---\nname: critic\ndescription: Reviewer that"),
        "{text}"
    );
    assert!(
        text.contains("tools: read, grep, find, ls\nmodel: inherit\n"),
        "{text}"
    );
    assert_eq!(
        (s.focus, s.selected().unwrap().def.name.as_str()),
        (Focus::Form, "critic")
    );
    keys(&mut s, &[Key::Escape, Key::Char('n'), Key::Char('1')]);
    typed(&mut s, "critic");
    keys(&mut s, &[Key::Enter]);
    assert!(
        s.message.as_ref().unwrap().1.contains("exists"),
        "taken names are refused"
    );
    keys(&mut s, &[Key::Escape]);
    select(&mut s, "reviewer");
    keys(&mut s, &[Key::Char('c'), Key::Enter, Key::Char('1')]);
    let copy = std::fs::read_to_string(f.global.join("reviewer-copy.md")).unwrap();
    assert!(
        copy.contains("model: openai/gpt-5") && copy.contains("Review the diff."),
        "{copy}"
    );
    keys(&mut s, &[Key::Escape, Key::Char('r'), Key::Ctrl('u')]);
    typed(&mut s, "second-opinion");
    keys(&mut s, &[Key::Enter]);
    assert!(!f.global.join("reviewer-copy.md").exists());
    let renamed = std::fs::read_to_string(f.global.join("second-opinion.md")).unwrap();
    assert!(
        renamed.starts_with("---\nname: second-opinion\n"),
        "{renamed}"
    );
    select(&mut s, "build");
    keys(&mut s, &[Key::Char('r')]);
    assert!(s.message.as_ref().unwrap().1.contains("built-in"));
}

#[test]
fn move_refuses_when_a_shared_folder_of_that_scope_has_the_agent() {
    let f = fixture();
    let shared = f._root.path().join("agent/agents/explore.md");
    write(&shared, "---\nmodel: openai/gpt-5\n---\n");
    let mut s = state(&f);
    select(&mut s, "explore");
    keys(&mut s, &[Key::Char('m')]);
    let message = &s.message.as_ref().unwrap().1;
    assert!(message.contains("exists. Delete it first."), "{message}");
    assert!(f.project.join("explore.md").exists() && shared.exists());
}

#[test]
fn delete_reset_and_scope_move() {
    let f = fixture();
    let mut s = state(&f);
    select(&mut s, "reviewer");
    keys(&mut s, &[Key::Char('m'), Key::Enter]);
    assert!(!f.global.join("reviewer.md").exists() && f.project.join("reviewer.md").exists());
    assert_eq!(
        s.selected().unwrap().def.source,
        crate::agent::Source::Project
    );
    keys(&mut s, &[Key::Char('d')]);
    assert!(screen(&s, 140).contains("Delete reviewer?"));
    keys(&mut s, &[Key::Char('2')]);
    assert!(
        f.project.join("reviewer.md").exists(),
        "cancel keeps the file"
    );
    keys(&mut s, &[Key::Char('d'), Key::Enter]);
    assert!(!f.project.join("reviewer.md").exists());
    assert!(s.entries.iter().all(|e| e.def.name != "reviewer"));
    select(&mut s, "explore");
    keys(&mut s, &[Key::Char('d'), Key::Enter]);
    assert!(!f.project.join("explore.md").exists());
    assert!(
        !s.selected().unwrap().override_scope().is_some(),
        "reset to the built-in"
    );
    select(&mut s, "fmt-rev");
    keys(&mut s, &[Key::Char('d')]);
    assert!(s.message.as_ref().unwrap().1.contains("/claude-plugins"));
}

#[test]
fn prompt_file_and_runs_tab() {
    let f = fixture();
    let mut s = state(&f);
    select(&mut s, "reviewer");
    let Effect::EditPrompt { text, .. } = keys(&mut s, &[Key::Char('p')]) else {
        panic!("p opens the editor");
    };
    assert_eq!(text, "Review the diff.");
    s.prompt_edited(Some("Review it well.\n".into()));
    assert!(s.dirty() && s.focus == Focus::Form);
    assert!(
        matches!(keys(&mut s, &[Key::Char('f')]), Effect::None),
        "a dirty form blocks f"
    );
    keys(&mut s, &[Key::Char('s'), Key::Escape]);
    let Effect::EditFile { path, text } = keys(&mut s, &[Key::Char('f')]) else {
        panic!("f opens the file");
    };
    assert!(text.ends_with("Review it well.\n"), "{text}");
    s.file_edited(&path, Some(text.replace("name: reviewer", "name: other")));
    assert!(s.message.as_ref().unwrap().1.contains("Rename with r"));
    keys(&mut s, &[Key::Char('u')]);
    assert_eq!(
        (s.tab, s.runs_agent.as_deref()),
        (Tab::Runs, Some("reviewer"))
    );
    assert!(screen(&s, 140).contains("Runs of reviewer"));
    keys(&mut s, &[Key::Char('a')]);
    assert!(screen(&s, 140).contains("Runs of all agents"));
    keys(&mut s, &[Key::Tab]);
    assert_eq!(s.tab, Tab::Settings, "tab goes Agents, Runs, Settings");
    for width in [40, 140] {
        let rendered =
            crate::ui::view::render(&s, &crate::ui::paint::Paint::default(), &[], width, 30);
        assert!(rendered.len() <= 30, "{width}: {} lines", rendered.len());
        assert!(
            rendered
                .iter()
                .all(|l| pi_ext_sdk::style::visible_width(l) <= width),
            "{width}: {rendered:?}"
        );
    }
    let settings = screen(&s, 140);
    assert!(
        settings.contains("[Settings]")
            && settings.contains("Features")
            && settings.contains("Workflows"),
        "{settings}"
    );
    keys(&mut s, &[Key::Tab]);
    assert_eq!(s.tab, Tab::Agents);
    keys(&mut s, &[Key::BackTab]);
    assert_eq!(s.tab, Tab::Settings);
    assert_eq!(keys(&mut s, &[Key::Char('q')]), Effect::Close);
}

#[test]
fn search_filters_the_list() {
    let f = fixture();
    let mut s = state(&f);
    keys(&mut s, &[Key::Char('/')]);
    typed(&mut s, "rev");
    keys(&mut s, &[Key::Enter]);
    let names: Vec<&str> = s
        .visible()
        .iter()
        .map(|&i| s.entries[i].def.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["reviewer", "fmt-rev", "advisor"],
        "name matches first, then descriptions"
    );
    keys(&mut s, &[Key::Escape]);
    assert_eq!(s.visible().len(), 6);
}

/// Every row the panel draws fits the screen, and the selected setting is on screen at each
/// step through the Settings tab, at phone and desktop sizes.
#[test]
fn settings_keep_the_selection_on_screen_at_every_size() {
    let f = fixture();
    let mut s = state(&f);
    s.tab = Tab::Settings;
    let paint = Paint::default();
    let total = s.settings.visible().len();
    for (width, rows) in [(56, 37), (40, 20), (80, 24), (140, 50), (30, 12)] {
        s.settings.row = 0;
        for step in 0..total {
            let lines = view::render(&s, &paint, &[], width, rows);
            assert!(
                lines.len() <= rows,
                "{width}x{rows} step {step}: {} lines",
                lines.len()
            );
            assert!(
                lines.iter().all(|l| style::visible_width(l) <= width),
                "{width}x{rows} step {step}: {lines:?}"
            );
            let plain: Vec<String> = lines.iter().map(|l| style::strip(l)).collect();
            let label = s.settings.selected().unwrap().label;
            let selected = plain
                .iter()
                .any(|l| l.starts_with("❯") && l.contains(&label[..label.len().min(8)]));
            assert!(
                selected,
                "{width}x{rows} step {step} ({label}) not on screen:\n{}",
                plain.join("\n")
            );
            if rows < 40 {
                assert!(
                    plain
                        .iter()
                        .any(|l| l.trim() == format!("({}/{total})", step + 1)),
                    "{width}x{rows} step {step}: no position line:\n{}",
                    plain.join("\n")
                );
            }
            assert!(
                !plain.iter().any(|l| l.contains('`')),
                "no raw backticks: {plain:?}"
            );
            let headings = [
                "Features",
                "Display",
                "Limits",
                "Agents and models",
                "Packages",
                "Advanced",
            ];
            for pair in plain.windows(2) {
                assert!(
                    !(headings.contains(&pair[0].trim()) && headings.contains(&pair[1].trim())),
                    "{width}x{rows} step {step}: a heading without rows:\n{}",
                    plain.join("\n")
                );
            }
            assert!(
                !plain
                    .iter()
                    .any(|l| l.ends_with('…') && l.contains("select")),
                "hints are cut: {plain:?}"
            );
            keys(&mut s, &[Key::Down]);
        }
    }
}

#[test]
fn runs_list_scrolls_and_detail_pages_by_the_screen() {
    let f = fixture();
    let mut s = state(&f);
    s.tab = Tab::Runs;
    let paint = Paint::default();
    let runs: Vec<crate::runs::Run> = (0..40)
        .map(|i| {
            let mut run =
                crate::runs::Run::new(&format!("sa{i:02}"), "explore", &format!("Task {i}"), true);
            run.progress.final_text = Some(
                (0..100)
                    .map(|n| format!("line {n}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            run
        })
        .collect();
    for _ in 0..30 {
        keys_with(&mut s, &[Key::Down], &runs);
    }
    let lines = view::render(&s, &paint, &runs, 56, 24);
    let plain: Vec<String> = lines.iter().map(|l| style::strip(l)).collect();
    assert!(lines.len() <= 24, "{}", lines.len());
    assert!(
        plain
            .iter()
            .any(|l| l.starts_with("❯") && l.contains("sa30")),
        "{}",
        plain.join("\n")
    );
    assert!(
        plain.iter().any(|l| l.trim() == "(31/40)"),
        "{}",
        plain.join("\n")
    );
    keys_with(&mut s, &[Key::Enter], &runs);
    let first = view::render(&s, &paint, &runs, 56, 24);
    assert!(first.len() <= 24, "{}", first.len());
    keys_with(&mut s, &[Key::PageDown], &runs);
    let paged: Vec<String> = view::render(&s, &paint, &runs, 56, 24)
        .iter()
        .map(|l| style::strip(l))
        .collect();
    let position = paged
        .iter()
        .find(|l| l.trim_start().starts_with("lines "))
        .cloned()
        .unwrap_or_default();
    assert!(
        !position.trim_start().starts_with("lines 1-"),
        "page down moves a screen: {}",
        paged.join("\n")
    );
    for _ in 0..50 {
        keys_with(&mut s, &[Key::PageDown], &runs);
    }
    let end: Vec<String> = view::render(&s, &paint, &runs, 56, 24)
        .iter()
        .map(|l| style::strip(l))
        .collect();
    let total = crate::render::detail_lines(&runs[30]).len();
    assert!(
        end.iter()
            .any(|l| l.trim_end().ends_with(&format!("of {total}"))
                && l.contains(&format!("-{total} "))),
        "the last page reaches the end: {}",
        end.join("\n")
    );
}

#[test]
fn the_background_tab_leaves_for_the_agents_of_the_daemon_extension() {
    let f = fixture();
    let mut s = state(&f);
    assert!(!screen(&s, 100).contains("Background"));
    s.setup.background = true;
    assert!(screen(&s, 100).contains("Settings  Background"));
    assert_eq!(s.key(&Key::BackTab, &[]), Effect::Background);
    assert_eq!(keys(&mut s, &[Key::Tab, Key::Tab]), Effect::None);
    assert_eq!(s.tab, Tab::Settings);
    assert!(screen(&s, 40).contains("[Settings]  Background"));
    assert_eq!(s.key(&Key::Tab, &[]), Effect::Background);
}
