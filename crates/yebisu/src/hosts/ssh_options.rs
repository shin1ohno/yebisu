//! SSH options on a saved host (C1.1): jumps through other saved hosts
//! (`-J`, `ProxyJump`) and a `HostKeyAlias`. The text grammar is a small,
//! closed subset of OpenSSH's: everything else is refused with a reason.
//!
//! `parse` sees saved target strings only, never display names (B2): a typed
//! hop is matched to exactly one saved target by its parsed `Target` and is
//! then stored and shown as that saved string.
// The Hosts sheet (U1) is the caller of `parse`, `render` and the reasons;
// M1 builds and tests them, so the iOS build sees them unused until then.
#![allow(dead_code, reason = "the U1 Hosts sheet calls the parser")]

use herdr_ssh::{MAX_JUMPS, PinName, Target};

/// The longest options text, in bytes.
pub(crate) const MAX_OPTIONS_BYTES: usize = 512;

/// A saved host's SSH options. The default is none: a direct connection
/// under the target's own pin name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SshOptions {
    /// Saved target strings, first contacted first; at most `MAX_JUMPS`.
    pub jumps: Vec<String>,
    /// The pin name, when not the target's own.
    pub host_key_alias: Option<PinName>,
}

impl SshOptions {
    /// No jump and no alias.
    pub(crate) fn is_empty(&self) -> bool {
        self.jumps.is_empty() && self.host_key_alias.is_none()
    }
}

/// Why options text was refused: one variant per row of C1.1's table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OptionError {
    IdentityFile,
    Command,
    Agent,
    Forwarding,
    User,
    Port,
    FixedPolicy,
    OptionForm,
    UnknownOption { token: String },
    JumpNone,
    HopNotTarget { hop: String },
    UnknownHop { hop: String },
    AmbiguousHop { hop: String, a: String, b: String },
    TooManyJumps,
    Repeat { target: String },
    SelfJump,
    RepeatPinName { pin_name: String },
    InvalidAlias,
    Twice { option: String },
    TooLong,
    Quote,
    IdeographicSpace,
    NonAscii,
}

impl OptionError {
    /// The `qa.state` code.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::IdentityFile => "identity-file",
            Self::Command => "command",
            Self::Agent => "agent",
            Self::Forwarding => "forwarding",
            Self::User => "user",
            Self::Port => "port",
            Self::FixedPolicy => "fixed-policy",
            Self::OptionForm => "option-form",
            Self::UnknownOption { .. } => "unknown-option",
            Self::JumpNone => "none",
            Self::HopNotTarget { .. } => "hop-not-target",
            Self::UnknownHop { .. } => "unknown-hop",
            Self::AmbiguousHop { .. } => "ambiguous-hop",
            Self::TooManyJumps => "too-many-jumps",
            Self::Repeat { .. } => "repeat",
            Self::SelfJump => "self-jump",
            Self::RepeatPinName { .. } => "repeat-pin-name",
            Self::InvalidAlias => "invalid-alias",
            Self::Twice { .. } => "twice",
            Self::TooLong => "too-long",
            Self::Quote => "quote",
            Self::IdeographicSpace => "ideographic-space",
            Self::NonAscii => "non-ascii",
        }
    }

    /// The reason shown under the field.
    pub(crate) fn text(&self) -> String {
        match self {
            Self::IdentityFile => {
                "This iPad signs with its own device key; key files are not used.".into()
            }
            Self::Command => {
                "Running a command to connect is not supported; use -J with saved hosts.".into()
            }
            Self::Agent => "This iPad has no agent to forward.".into(),
            Self::Forwarding => {
                "Use Forward port\u{2026} for a port; other forwarding is not supported.".into()
            }
            Self::User => "Write the user in the Host field: user@host.".into(),
            Self::Port => "Write the port in the Host field: user@host:port.".into(),
            Self::FixedPolicy => "This iPad never prompts and always waits 10 s.".into(),
            Self::OptionForm => "Write -o Keyword=value.".into(),
            Self::UnknownOption { token } => format!("Not supported here: {token}."),
            Self::JumpNone => "Leave SSH options empty for a direct connection.".into(),
            Self::HopNotTarget { hop } => {
                format!("A jump is written as user@host[:port]: {hop}.")
            }
            Self::UnknownHop { hop } => {
                format!("{hop} is not a saved host. Add it in Hosts first.")
            }
            Self::AmbiguousHop { hop, a, b } => format!(
                "{hop} matches more than one saved host ({a}, {b}). Delete the extra one in Hosts."
            ),
            Self::TooManyJumps => "Too many jumps (the limit is 3).".into(),
            Self::Repeat { target } => format!("This route repeats {target}."),
            Self::SelfJump => "The jump cannot be the host itself.".into(),
            Self::RepeatPinName { pin_name } => {
                format!("Two hosts in this route share the key name {pin_name}.")
            }
            Self::InvalidAlias => {
                "HostKeyAlias must be a host name such as work-pro.home.local.".into()
            }
            Self::Twice { option } => format!("{option} is given twice."),
            Self::TooLong => "SSH options are limited to 512 bytes.".into(),
            Self::Quote => "Quotes and backslashes are not used here.".into(),
            Self::IdeographicSpace => {
                "Use an ASCII space between options (an ideographic space was typed).".into()
            }
            Self::NonAscii => "SSH options are ASCII only.".into(),
        }
    }
}

/// The accepted rows, each allowed once across all its forms.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Jump,
    Alias,
    NoTty,
    BatchMode,
    ConnectTimeout,
}

impl Row {
    fn option(self) -> &'static str {
        match self {
            Self::Jump => "-J",
            Self::Alias => "HostKeyAlias",
            Self::NoTty => "-T",
            Self::BatchMode => "BatchMode",
            Self::ConnectTimeout => "ConnectTimeout",
        }
    }
}

/// What the tokens said before the hops are matched to saved targets.
#[derive(Default)]
struct Typed {
    rows: Vec<Row>,
    jumps: Option<String>,
    alias: Option<String>,
}

impl Typed {
    fn take(&mut self, row: Row) -> Result<(), OptionError> {
        if self.rows.contains(&row) {
            return Err(OptionError::Twice {
                option: row.option().to_owned(),
            });
        }
        self.rows.push(row);
        Ok(())
    }
}

/// Parses the options text typed for `host` against the saved targets.
pub(crate) fn parse(
    text: &str,
    saved_targets: &[String],
    host: &str,
) -> Result<SshOptions, OptionError> {
    check_text(text)?;
    let mut typed = Typed::default();
    let mut tokens = text.split([' ', '\t']).filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        if token == "-J" {
            typed.take(Row::Jump)?;
            typed.jumps = Some(tokens.next().unwrap_or_default().to_owned());
        } else if let Some(list) = token.strip_prefix("-J") {
            typed.take(Row::Jump)?;
            typed.jumps = Some(list.to_owned());
        } else if token == "-o" {
            let Some(pair) = tokens.next() else {
                return Err(OptionError::OptionForm);
            };
            keyword(&mut typed, pair, &format!("-o {pair}"))?;
        } else if let Some(pair) = token.strip_prefix("-o") {
            keyword(&mut typed, pair, token)?;
        } else {
            flag(&mut typed, token)?;
        }
    }
    resolve(typed, saved_targets, host)
}

/// The text rules: length, then each character in order.
fn check_text(text: &str) -> Result<(), OptionError> {
    if text.len() > MAX_OPTIONS_BYTES {
        return Err(OptionError::TooLong);
    }
    for c in text.chars() {
        if c == '\u{3000}' {
            return Err(OptionError::IdeographicSpace);
        }
        if !c.is_ascii() {
            return Err(OptionError::NonAscii);
        }
        if matches!(c, '"' | '\'' | '\\') || (c.is_ascii_control() && c != '\t') {
            return Err(OptionError::Quote);
        }
    }
    Ok(())
}

/// A token that is not `-J` or `-o`.
fn flag(typed: &mut Typed, token: &str) -> Result<(), OptionError> {
    let unknown = || OptionError::UnknownOption {
        token: token.to_owned(),
    };
    let Some(rest) = token.strip_prefix('-') else {
        return Err(unknown());
    };
    let mut chars = rest.chars();
    let (Some(letter), attached) = (chars.next(), chars.as_str()) else {
        return Err(unknown());
    };
    match (letter, attached.is_empty()) {
        ('i', _) => Err(OptionError::IdentityFile),
        ('A', true) => Err(OptionError::Agent),
        ('L' | 'R' | 'D' | 'W', _) => Err(OptionError::Forwarding),
        ('l', _) => Err(OptionError::User),
        ('p', _) => Err(OptionError::Port),
        ('T', true) => typed.take(Row::NoTty),
        _ => Err(unknown()),
    }
}

/// One `Keyword=value` pair of `-o`; `shown` is the option as typed.
fn keyword(typed: &mut Typed, pair: &str, shown: &str) -> Result<(), OptionError> {
    let Some((key, value)) = pair.split_once('=') else {
        return Err(OptionError::OptionForm);
    };
    match key.to_ascii_lowercase().as_str() {
        "identityfile" => Err(OptionError::IdentityFile),
        "proxycommand" => Err(OptionError::Command),
        "forwardagent" => Err(OptionError::Agent),
        "user" => Err(OptionError::User),
        "port" => Err(OptionError::Port),
        "proxyjump" => {
            typed.take(Row::Jump)?;
            typed.jumps = Some(value.to_owned());
            Ok(())
        }
        "hostkeyalias" => {
            typed.take(Row::Alias)?;
            typed.alias = Some(value.to_owned());
            Ok(())
        }
        "batchmode" if value.eq_ignore_ascii_case("yes") => typed.take(Row::BatchMode),
        "connecttimeout" if value == "10" => typed.take(Row::ConnectTimeout),
        "batchmode" | "connecttimeout" => Err(OptionError::FixedPolicy),
        _ => Err(OptionError::UnknownOption {
            token: shown.to_owned(),
        }),
    }
}

/// Matches the hops to saved targets and checks what the text, the target
/// list and `host` show. The chain-level rules are `routes::spec`'s.
fn resolve(typed: Typed, saved: &[String], host: &str) -> Result<SshOptions, OptionError> {
    let own = Target::parse(host).ok();
    let mut options = SshOptions::default();
    if let Some(list) = typed.jumps {
        if list.eq_ignore_ascii_case("none") {
            return Err(OptionError::JumpNone);
        }
        let hops: Vec<&str> = list.split(',').collect();
        if hops.len() > MAX_JUMPS {
            return Err(OptionError::TooManyJumps);
        }
        let mut seen: Vec<Target> = Vec::new();
        for hop in hops {
            let (saved_target, parsed) = saved_hop(hop, saved)?;
            if own
                .as_ref()
                .is_some_and(|own| own.host == parsed.host && own.port == parsed.port)
            {
                return Err(OptionError::SelfJump);
            }
            if seen
                .iter()
                .any(|earlier| earlier.host == parsed.host && earlier.port == parsed.port)
            {
                return Err(OptionError::Repeat {
                    target: saved_target,
                });
            }
            seen.push(parsed);
            options.jumps.push(saved_target);
        }
    }
    if let Some(alias) = typed.alias {
        let alias = PinName::alias(&alias).map_err(|_| OptionError::InvalidAlias)?;
        if own.as_ref().map(Target::pin_name).as_ref() != Some(&alias) {
            options.host_key_alias = Some(alias);
        }
    }
    let pin_name = options
        .host_key_alias
        .clone()
        .or_else(|| own.as_ref().map(Target::pin_name));
    if let Some(pin_name) = pin_name {
        for jump in &options.jumps {
            if Target::parse(jump).is_ok_and(|jump| jump.pin_name() == pin_name) {
                return Err(OptionError::RepeatPinName {
                    pin_name: pin_name.as_str().to_owned(),
                });
            }
        }
    }
    Ok(options)
}

/// The one saved target that `hop` names, as stored, and its parsed form.
fn saved_hop(hop: &str, saved: &[String]) -> Result<(String, Target), OptionError> {
    let parsed = Target::parse(hop).map_err(|_| OptionError::HopNotTarget {
        hop: hop.to_owned(),
    })?;
    let mut matches = saved
        .iter()
        .filter(|target| Target::parse(target).is_ok_and(|target| target == parsed));
    match (matches.next(), matches.next()) {
        (Some(only), None) => Ok((only.clone(), parsed)),
        (Some(a), Some(b)) => Err(OptionError::AmbiguousHop {
            hop: hop.to_owned(),
            a: a.clone(),
            b: b.clone(),
        }),
        (None, _) => Err(OptionError::UnknownHop {
            hop: hop.to_owned(),
        }),
    }
}

/// The options as text: `-J <t1>,<t2> -o HostKeyAlias=<name>`, or empty.
pub(crate) fn render(options: &SshOptions) -> String {
    let mut parts = Vec::new();
    if !options.jumps.is_empty() {
        parts.push(format!("-J {}", options.jumps.join(",")));
    }
    if let Some(alias) = &options.host_key_alias {
        parts.push(format!("-o HostKeyAlias={}", alias.as_str()));
    }
    parts.join(" ")
}
