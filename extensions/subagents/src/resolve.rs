//! Agent types and models from what the caller typed: agent names without case, short model
//! names among the models pi can use, and the model scope.

use std::cmp::Ordering;

use crate::agent::{AgentDef, THINKING_LEVELS, is_claude_alias};
use crate::config::{Config, UnknownAgent, glob_match};
use crate::defaults::GENERAL;

/// An agent the caller asked for, with a note when it is not the one named.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub agent: AgentDef,
    pub note: Option<String>,
}

fn squash(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn enabled(agent: &AgentDef, config: &Config) -> bool {
    agent.enabled
        && !config
            .disabled_agents
            .contains(&agent.name.to_ascii_lowercase())
}

enum Lookup<'a> {
    Found(&'a AgentDef),
    Disabled(&'a AgentDef),
    Ambiguous(Vec<&'a AgentDef>),
    Unknown,
}

fn lookup<'a>(agents: &'a [AgentDef], wanted: &str, config: &Config) -> Lookup<'a> {
    let wanted_lower = wanted.trim().to_ascii_lowercase();
    let wanted_squashed = squash(wanted);
    let exact = agents
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&wanted_lower))
        .or_else(|| {
            let same: Vec<&AgentDef> = agents
                .iter()
                .filter(|a| squash(&a.name) == wanted_squashed)
                .collect();
            (same.len() == 1).then(|| same[0])
        });
    if let Some(agent) = exact {
        return if enabled(agent, config) {
            Lookup::Found(agent)
        } else {
            Lookup::Disabled(agent)
        };
    }
    if wanted_squashed.is_empty() {
        return Lookup::Unknown;
    }
    let prefixed: Vec<&AgentDef> = agents
        .iter()
        .filter(|a| enabled(a, config) && squash(&a.name).starts_with(&wanted_squashed))
        .collect();
    match prefixed.len() {
        0 => Lookup::Unknown,
        1 => Lookup::Found(prefixed[0]),
        _ => Lookup::Ambiguous(prefixed),
    }
}

/// The agent for `wanted`: the same name without case and separators, else a unique prefix.
/// An unknown, disabled, or ambiguous name falls back to `general-purpose` or fails, by
/// `unknownAgent`.
pub fn agent(agents: &[AgentDef], wanted: &str, config: &Config) -> Result<Resolved, String> {
    let names = || {
        let names: Vec<&str> = agents
            .iter()
            .filter(|a| enabled(a, config))
            .map(|a| a.name.as_str())
            .collect();
        names.join(", ")
    };
    let problem = match lookup(agents, wanted, config) {
        Lookup::Found(agent) => {
            let note = (!agent.name.eq_ignore_ascii_case(wanted.trim()))
                .then(|| format!("agent \"{wanted}\" matched {}", agent.name));
            return Ok(Resolved {
                agent: agent.clone(),
                note,
            });
        }
        Lookup::Disabled(agent) => format!("Agent \"{}\" is disabled", agent.name),
        Lookup::Ambiguous(found) => {
            let found: Vec<&str> = found.iter().map(|a| a.name.as_str()).collect();
            format!("Agent \"{wanted}\" is ambiguous ({})", found.join(", "))
        }
        Lookup::Unknown => format!("Unknown agent \"{wanted}\""),
    };
    let fallback = agents
        .iter()
        .find(|a| a.name == GENERAL && enabled(a, config));
    match (config.unknown_agent, fallback) {
        (UnknownAgent::Fallback, Some(general)) => Ok(Resolved {
            agent: general.clone(),
            note: Some(format!("{problem}; used {GENERAL}")),
        }),
        _ => Err(format!("{problem}. Available: {}.", names())),
    }
}

/// A model pi can use now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Available {
    pub provider: String,
    pub id: String,
    pub name: String,
    pub context_window: Option<u64>,
}

impl Available {
    pub fn reference(&self) -> String {
        format!("{}/{}", self.provider, self.id)
    }

    pub fn from_json(models: &serde_json::Value) -> Vec<Available> {
        let list = models.as_array().into_iter().flatten();
        list.filter_map(|m| {
            Some(Available {
                provider: m["provider"].as_str()?.to_owned(),
                id: m["id"].as_str()?.to_owned(),
                name: m["name"].as_str().unwrap_or("").to_owned(),
                context_window: m["contextWindow"].as_u64(),
            })
        })
        .collect()
    }
}

/// `sonnet:high` → (`sonnet`, `high`) when the suffix is a thinking level.
pub fn split_thinking(text: &str) -> (&str, Option<&str>) {
    match text.rsplit_once(':') {
        Some((model, level)) if THINKING_LEVELS.contains(&level) => (model, Some(level)),
        _ => (text, None),
    }
}

/// Compares versions in names, so `claude-sonnet-4-5` ranks above `claude-sonnet-4`.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let chunks = |s: &str| -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, chunk)) if *d == digit => chunk.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    };
    let (a, b) = (chunks(a), chunks(b));
    for (x, y) in a.iter().zip(&b) {
        let order = match (x.0, y.0) {
            (true, true) => {
                x.1.parse::<u64>()
                    .unwrap_or(0)
                    .cmp(&y.1.parse::<u64>().unwrap_or(0))
            }
            _ => x.1.cmp(&y.1),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

/// The best model for `wanted` among `models`: exact `provider/id`, exact id, then the models
/// whose `provider/id` or name contains every word of `wanted`, newest version first.
pub fn model<'a>(wanted: &str, models: &'a [Available]) -> Result<&'a Available, String> {
    let wanted = wanted.trim();
    let lower = wanted.to_ascii_lowercase();
    if let Some(found) = models
        .iter()
        .find(|m| m.reference().eq_ignore_ascii_case(wanted))
    {
        return Ok(found);
    }
    let (provider, rest) = match lower.split_once('/') {
        Some((p, r)) => (Some(p.to_owned()), r.to_owned()),
        None => (None, lower.clone()),
    };
    let pool: Vec<&Available> = models
        .iter()
        .filter(|m| {
            provider
                .as_ref()
                .is_none_or(|p| m.provider.eq_ignore_ascii_case(p))
        })
        .collect();
    let same_id: Vec<&&Available> = pool
        .iter()
        .filter(|m| m.id.eq_ignore_ascii_case(&rest))
        .collect();
    match same_id.len() {
        1 => return Ok(same_id[0]),
        n if n > 1 => {
            let refs: Vec<String> = same_id.iter().map(|m| m.reference()).collect();
            return Err(format!(
                "Model \"{wanted}\" is ambiguous ({}); use provider/id.",
                refs.join(", ")
            ));
        }
        _ => {}
    }
    let words: Vec<&str> = rest
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .filter(|w| !w.is_empty())
        .collect();
    let mut hits: Vec<(&Available, i32)> = pool
        .iter()
        .filter_map(|m| {
            let hay = format!("{} {}", m.reference(), m.name).to_ascii_lowercase();
            if words.is_empty() || !words.iter().all(|w| hay.contains(w)) {
                return None;
            }
            let id = m.id.to_ascii_lowercase();
            let mut score = 0;
            if id.contains(&rest) {
                score += 2;
            }
            if id.starts_with(&rest) {
                score += 1;
            }
            Some((*m, score))
        })
        .collect();
    hits.sort_by(|(a, sa), (b, sb)| sb.cmp(sa).then_with(|| natural_cmp(&b.id, &a.id)));
    match hits.first() {
        Some((found, _)) => Ok(found),
        None => {
            let mut close: Vec<String> = pool
                .iter()
                .filter(|m| {
                    words
                        .iter()
                        .any(|w| m.reference().to_ascii_lowercase().contains(w))
                })
                .take(5)
                .map(|m| m.reference())
                .collect();
            if close.is_empty() {
                close = models.iter().take(5).map(Available::reference).collect();
            }
            Err(format!(
                "No available model matches \"{wanted}\". Some available models: {}.",
                close.join(", ")
            ))
        }
    }
}

/// Whether `reference` (`provider/id`) is inside `scope`. `scoped` stands for pi's scoped models.
pub fn in_scope(reference: &str, scope: &[String], scoped: &[String]) -> bool {
    scope.is_empty()
        || scope.iter().any(|pattern| {
            if pattern == "scoped" {
                scoped.iter().any(|s| s.eq_ignore_ascii_case(reference))
            } else {
                glob_match(pattern, reference)
            }
        })
}

/// Where a model came from, which decides what the scope does with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The tool call's `model`: outside the scope is an error.
    Call,
    /// The agent file's `model`: outside the scope runs with a warning.
    Profile,
}

/// The model and thinking level for a run, with notes for the result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelChoice {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub notes: Vec<String>,
}

/// Resolves `wanted` among `available` and checks the scope. A Claude alias without a match
/// inherits the session model. `available` empty (pi did not answer) passes the text through.
pub fn choose_model(
    wanted: &str,
    origin: Origin,
    available: &[Available],
    scope: &[String],
    scoped: &[String],
) -> Result<ModelChoice, String> {
    let (name, thinking) = split_thinking(wanted.trim());
    let mut choice = ModelChoice {
        thinking: thinking.map(str::to_owned),
        ..ModelChoice::default()
    };
    if available.is_empty() {
        choice.model = Some(name.to_owned());
        return Ok(choice);
    }
    let in_scope_models: Vec<Available> = available
        .iter()
        .filter(|m| in_scope(&m.reference(), scope, scoped))
        .cloned()
        .collect();
    let pool = if origin == Origin::Call && !scope.is_empty() {
        &in_scope_models
    } else {
        available
    };
    let found = match model(name, pool) {
        Ok(found) => found.clone(),
        Err(_) if is_claude_alias(name) => {
            choice.notes.push(format!(
                "no available model matches \"{name}\"; used the session model"
            ));
            return Ok(choice);
        }
        Err(err)
            if origin == Origin::Call && !scope.is_empty() && model(name, available).is_ok() =>
        {
            return Err(format!(
                "Model \"{name}\" is outside the model scope ({}). {err}",
                scope.join(", ")
            ));
        }
        Err(err) => return Err(err),
    };
    let reference = found.reference();
    if !in_scope(&reference, scope, scoped) {
        match origin {
            Origin::Call => {
                return Err(format!(
                    "Model {reference} is outside the model scope ({}).",
                    scope.join(", ")
                ));
            }
            Origin::Profile => choice.notes.push(format!(
                "the agent's model {reference} is outside the model scope ({})",
                scope.join(", ")
            )),
        }
    }
    if !reference.eq_ignore_ascii_case(name) {
        choice
            .notes
            .push(format!("model \"{name}\" matched {reference}"));
    }
    choice.model = Some(reference);
    Ok(choice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults::builtin_agents;

    fn models() -> Vec<Available> {
        [
            ("anthropic", "claude-sonnet-4"),
            ("anthropic", "claude-sonnet-4-5"),
            ("anthropic", "claude-haiku-4-5"),
            ("openai", "gpt-5"),
            ("openai", "gpt-5.5"),
            ("openrouter", "gpt-5"),
        ]
        .iter()
        .map(|(p, id)| Available {
            provider: (*p).into(),
            id: (*id).into(),
            name: String::new(),
            context_window: None,
        })
        .collect()
    }

    #[test]
    fn agent_names_match_without_case_and_fall_back() {
        let agents = builtin_agents();
        let config = Config::default();
        assert_eq!(
            agent(&agents, "Explore", &config).unwrap().agent.name,
            "explore"
        );
        assert_eq!(
            agent(&agents, "GENERAL_PURPOSE", &config)
                .unwrap()
                .agent
                .name,
            GENERAL
        );
        assert_eq!(
            agent(&agents, "adv", &config).unwrap().agent.name,
            "advisor"
        );
        let unknown = agent(&agents, "reviewer", &config).unwrap();
        assert_eq!(unknown.agent.name, GENERAL);
        assert!(unknown.note.unwrap().contains("Unknown agent"));
        let strict = Config {
            unknown_agent: UnknownAgent::Fail,
            ..Config::default()
        };
        let err = agent(&agents, "reviewer", &strict).unwrap_err();
        assert!(
            err.contains("Available: explore, build, advisor, general-purpose"),
            "{err}"
        );
        let disabled = Config {
            disabled_agents: vec!["build".into()],
            ..strict.clone()
        };
        assert!(
            agent(&agents, "Build", &disabled)
                .unwrap_err()
                .contains("disabled")
        );
        let mut two = builtin_agents();
        two.push(AgentDef::new("explorer", crate::agent::Source::Global));
        assert!(
            agent(&two, "expl", &strict)
                .unwrap_err()
                .contains("ambiguous")
        );
    }

    #[test]
    fn models_match_short_names_and_newest_versions() {
        let models = models();
        assert_eq!(model("sonnet", &models).unwrap().id, "claude-sonnet-4-5");
        assert_eq!(
            model("anthropic/claude-sonnet-4", &models).unwrap().id,
            "claude-sonnet-4"
        );
        assert_eq!(model("haiku", &models).unwrap().id, "claude-haiku-4-5");
        assert!(model("gpt-5", &models).unwrap_err().contains("ambiguous"));
        assert_eq!(
            model("openai/gpt-5", &models).unwrap().reference(),
            "openai/gpt-5"
        );
        assert_eq!(model("gpt 5.5", &models).unwrap().id, "gpt-5.5");
        assert!(
            model("gemini", &models)
                .unwrap_err()
                .contains("No available model")
        );
        assert_eq!(split_thinking("sonnet:high"), ("sonnet", Some("high")));
        assert_eq!(split_thinking("ollama/qwen:7b"), ("ollama/qwen:7b", None));
    }

    #[test]
    fn scope_errors_for_calls_and_warns_for_profiles() {
        let models = models();
        let scope = vec!["anthropic/*".to_owned()];
        let call = choose_model("gpt-5.5", Origin::Call, &models, &scope, &[]).unwrap_err();
        assert!(call.contains("outside the model scope"), "{call}");
        let profile = choose_model("gpt-5.5", Origin::Profile, &models, &scope, &[]).unwrap();
        assert_eq!(profile.model.as_deref(), Some("openai/gpt-5.5"));
        assert!(
            profile
                .notes
                .iter()
                .any(|n| n.contains("outside the model scope"))
        );
        let scoped = choose_model(
            "sonnet:low",
            Origin::Call,
            &models,
            &["scoped".into()],
            &["anthropic/claude-sonnet-4".into()],
        )
        .unwrap();
        assert_eq!(scoped.model.as_deref(), Some("anthropic/claude-sonnet-4"));
        assert_eq!(scoped.thinking.as_deref(), Some("low"));
        let alias = choose_model("opus", Origin::Profile, &models, &[], &[]).unwrap();
        assert_eq!(alias.model, None);
    }
}
