//! Which Herdr 2 terminal only shows another (SH1-622).
//!
//! `hc attach X` puts terminal X on the terminal V it runs in, and
//! herdr-core copies X's agent status and title into V, so one agent would
//! have two AGENTS rows. V shows X while V's foreground process is
//! `hc attach [options] X` (`herdr-core attach`, the same program). Only the
//! command line counts, never a status, an app or a title: distinct agents
//! share those. A command line this does not read, or a target that is not
//! one terminal of the same list, shows nothing, so the cost of a miss is a
//! second row, never a lost one.
use super::other_machine;
use sheprd_core_client::wire::Terminal;
use std::collections::BTreeMap;

/// The program `hc` is (`herdr-core`), by either name.
const PROGRAMS: [&str; 2] = ["hc", "herdr-core"];

/// The terminal `argv` attaches to, when it is `hc attach [options] X`
/// (`hc attach --help`, herdr-core 0.1.13). No target, help, or an option
/// this does not know names nothing: a new option could take a value where
/// the target was read.
pub(crate) fn attach_target(argv: &[String]) -> Option<&str> {
    let (program, rest) = argv.split_first()?;
    let (command, options) = rest.split_first()?;
    let program = program.rsplit('/').next().unwrap_or(program);
    if !PROGRAMS.contains(&program) || command != "attach" {
        return None;
    }
    let mut options = options.iter().map(String::as_str);
    while let Some(option) = options.next() {
        match option {
            "--json" | "--observe" => {}
            "--history" => {
                options.next()?;
            }
            option if option.starts_with("--history=") => {}
            option if option.starts_with('-') => return None,
            target => return Some(target),
        }
    }
    None
}

/// Each terminal of `terminals` that shows another one of the same list,
/// and the address of the one it shows. A viewer on a machine this core
/// added ran `hc attach` there, so its target is one of that machine's
/// terminals, never one of this core's own.
pub(crate) fn views(terminals: &[Terminal]) -> BTreeMap<String, String> {
    terminals
        .iter()
        .filter_map(|viewer| {
            let target = attach_target(&viewer.foreground.as_ref()?.argv)?;
            let shown = match other_machine(&viewer.address) {
                Some((machine, _)) => resolve(terminals, &format!("{machine}/{target}"))?,
                None => resolve(terminals, target)?,
            };
            (shown != viewer.address).then(|| (viewer.address.clone(), shown.to_owned()))
        })
        .collect()
}

/// The one terminal `target` names, as `hc attach` takes it: an address,
/// else a name, alone or on its machine (`box/review`). A name two
/// terminals share names none.
fn resolve<'a>(terminals: &'a [Terminal], target: &str) -> Option<&'a str> {
    if let Some(terminal) = terminals.iter().find(|terminal| terminal.address == target) {
        return Some(&terminal.address);
    }
    let (machine, name) = match other_machine(target) {
        Some((machine, name)) => (Some(machine), name),
        None => (None, target),
    };
    let mut named = terminals.iter().filter(|terminal| {
        terminal.name.as_deref() == Some(name)
            && machine.is_none_or(|machine| {
                other_machine(&terminal.address).is_some_and(|(on, _)| on == machine)
            })
    });
    let one = named.next()?;
    named.next().is_none().then_some(one.address.as_str())
}
