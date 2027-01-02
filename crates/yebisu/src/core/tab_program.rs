//! What a new Herdr 2 tab runs when it is not the default shell: a telnet
//! session (App Store review 8293375600), or a shell on a machine the host's
//! core added (herdr-app#1761). The program goes to the core as separate
//! words, never through a shell.

/// The program of a new tab; the default is this core's own default shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TabProgram {
    /// Empty for the default shell.
    pub(crate) argv: Vec<String>,
    /// A machine this core added; `None` for the core's own.
    pub(crate) on: Option<String>,
}

const TELNET_PORT: u16 = 23;

/// A telnet destination, reached from the host and not from this iPad.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Telnet {
    address: String,
    port: u16,
}

impl Telnet {
    /// `telnet 10.0.0.5 2323`, the port optional. `None` for anything else:
    /// an address that telnet could read as an option, or more words.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        if !words.next()?.eq_ignore_ascii_case("telnet") {
            return None;
        }
        let address = words.next()?;
        let port = match words.next() {
            None => TELNET_PORT,
            Some(port) if port.bytes().all(|byte| byte.is_ascii_digit()) => port.parse().ok()?,
            Some(_) => return None,
        };
        let plain = address.starts_with(|c: char| c.is_ascii_alphanumeric() || c == ':')
            && address.len() <= 253
            && address
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".:-_".contains(&byte));
        (plain && port != 0 && words.next().is_none()).then(|| Self {
            address: address.to_owned(),
            port,
        })
    }

    pub(crate) fn program(&self) -> TabProgram {
        TabProgram {
            argv: vec!["telnet".into(), self.address.clone(), self.port.to_string()],
            on: None,
        }
    }

    pub(crate) fn address(&self) -> &str {
        &self.address
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }
}

#[cfg(test)]
#[path = "tab_program_tests.rs"]
mod tests;
