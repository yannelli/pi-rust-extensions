//! The `usage` of a command: its subcommands, arguments, and options, for a host's menus.

use serde::{Deserialize, Serialize};

/// The type of a command argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArgKind {
    /// One word without spaces.
    String,
    Integer,
    Number,
    /// The rest of the line, spaces included. Only the last argument.
    Text,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub description: Option<String>,
}

/// A positional argument of a command or subcommand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Arg {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub kind: ArgKind,
    pub required: bool,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub choices: Vec<Choice>,
    /// One of [`crate::schema::SUGGESTIONS`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub suggest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub default: Option<String>,
}

impl Arg {
    fn of(name: &str, kind: ArgKind) -> Self {
        Self {
            name: name.to_owned(),
            description: None,
            kind,
            required: true,
            choices: Vec::new(),
            suggest: None,
            default: None,
        }
    }

    pub fn string(name: &str) -> Self {
        Self::of(name, ArgKind::String)
    }

    pub fn integer(name: &str) -> Self {
        Self::of(name, ArgKind::Integer)
    }

    pub fn number(name: &str) -> Self {
        Self::of(name, ArgKind::Number)
    }

    pub fn text(name: &str) -> Self {
        Self::of(name, ArgKind::Text)
    }

    /// A word that is one of `values`.
    pub fn choice(name: &str, values: &[&str]) -> Self {
        let mut arg = Self::string(name);
        arg.choices = values
            .iter()
            .map(|value| Choice {
                value: (*value).to_owned(),
                description: None,
            })
            .collect();
        arg
    }

    /// A word that is one of the values, each with a short explanation.
    pub fn choice_described(name: &str, values: &[(&str, &str)]) -> Self {
        let mut arg = Self::string(name);
        arg.choices = values
            .iter()
            .map(|(value, description)| Choice {
                value: (*value).to_owned(),
                description: Some((*description).to_owned()),
            })
            .collect();
        arg
    }

    pub fn describe(mut self, description: &str) -> Self {
        self.description = Some(description.to_owned());
        self
    }

    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn suggest(mut self, kind: &str) -> Self {
        self.suggest = Some(kind.to_owned());
        self
    }

    pub fn default(mut self, value: &str) -> Self {
        self.default = Some(value.to_owned());
        self
    }
}

/// A `--name` option, with or without a value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opt {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub value: Option<Arg>,
    /// Options of one group exclude each other, such as `--project` and `--repo`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub group: Option<String>,
}

impl Opt {
    /// An option without a value, such as `--project`.
    pub fn flag(name: &str, description: &str) -> Self {
        Self {
            name: name.to_owned(),
            description: Some(description.to_owned()).filter(|d| !d.is_empty()),
            value: None,
            group: None,
        }
    }

    /// An option followed by a value, such as `--repo owner/name`.
    pub fn value(name: &str, description: &str, value: Arg) -> Self {
        Self {
            value: Some(value),
            ..Self::flag(name, description)
        }
    }

    pub fn group(mut self, group: &str) -> Self {
        self.group = Some(group.to_owned());
        self
    }
}

/// What follows a command or subcommand name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub args: Vec<Arg>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub options: Vec<Opt>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub subcommands: Vec<Subcommand>,
    /// It opens a panel in pi's TUI; without a UI it prints text instead.
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub panel: bool,
    /// It starts an agent turn.
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub agent: bool,
    /// It changes files or settings, so a host asks before it runs it from a menu.
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub changes: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subcommand {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub description: Option<String>,
    #[serde(flatten)]
    pub usage: Usage,
}

impl Usage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn arg(mut self, arg: Arg) -> Self {
        self.args.push(arg);
        self
    }

    pub fn opt(mut self, opt: Opt) -> Self {
        self.options.push(opt);
        self
    }

    pub fn sub(mut self, name: &str, description: &str, usage: Usage) -> Self {
        self.subcommands.push(Subcommand {
            name: name.to_owned(),
            description: Some(description.to_owned()).filter(|d| !d.is_empty()),
            usage,
        });
        self
    }

    pub fn panel(mut self) -> Self {
        self.panel = true;
        self
    }

    pub fn agent(mut self) -> Self {
        self.agent = true;
        self
    }

    pub fn changes(mut self) -> Self {
        self.changes = true;
        self
    }

    /// Problems that make a menu wrong: a `text` argument before the last one, a required
    /// argument after an optional one, or a duplicate name.
    pub fn check(&self) -> Result<(), String> {
        for (index, arg) in self.args.iter().enumerate() {
            if arg.kind == ArgKind::Text && index + 1 != self.args.len() {
                return Err(format!("text argument {} must be the last", arg.name));
            }
            if arg.required && self.args[..index].iter().any(|before| !before.required) {
                return Err(format!(
                    "required argument {} follows an optional one",
                    arg.name
                ));
            }
        }
        for (index, sub) in self.subcommands.iter().enumerate() {
            if self.subcommands[..index].iter().any(|s| s.name == sub.name) {
                return Err(format!("subcommand {} appears twice", sub.name));
            }
            sub.usage
                .check()
                .map_err(|err| format!("{}: {err}", sub.name))?;
        }
        for opt in &self.options {
            if !opt.name.starts_with("--") {
                return Err(format!("option {} must start with --", opt.name));
            }
        }
        Ok(())
    }
}
