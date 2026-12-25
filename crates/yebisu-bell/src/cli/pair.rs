//! `yebisu-bell pair`: shows the code, then asks for the six digits.

use super::{NOT_RUNNING, Out, control};
use crate::{
    Error, Result,
    control::{Reply, Request, Verdict, client::Answerer},
    paths::StateDir,
};
use std::{io, thread};

pub(super) fn run(state: &StateDir, address: Option<String>, out: &Out) -> Result<()> {
    let mut client = control(state, &Request::Pair { address })?.ok_or(NOT_RUNNING)?;
    let mut answerer = Some(client.answerer()?);
    loop {
        let reply = client.reply()?;
        if out.json(&reply)? {
            // For programs too the digits come from whoever reads the device.
        } else {
            show(state, &reply, out)?;
        }
        match reply {
            Reply::Code { .. } => {}
            Reply::Claimed { .. } => {
                let answerer = answerer.take().ok_or(Error::Stopped("the pairing"))?;
                // A thread, because the pairing can also end while nobody types.
                thread::spawn(move || ask(answerer));
            }
            _ => return Ok(()),
        }
    }
}

fn show(state: &StateDir, reply: &Reply, out: &Out) -> Result<()> {
    match reply {
        Reply::Code {
            link,
            qr,
            address,
            lifetime_ms,
        } => out.text(&format!(
            "{qr}\nScan this with the yebisu app within {} seconds. It leads to {address}\n\
             Without a camera, open this link on the device:\n  {link}\n",
            lifetime_ms / 1_000
        )),
        Reply::Claimed { name, kind } => out.text(&format!(
            "\n{name} ({kind}) wants to pair and shows six digits.\n\
             Type them here, or press Enter to refuse: "
        )),
        Reply::Paired { device } => {
            out.text(&format!("Paired. Its identifier is {device}\n"))?;
            out.text(&super::link::not_accepting(state)?)
        }
        _ => Err(Error::Stopped("the pairing")),
    }
}

/// Reads one line of the keyboard. The end of the input refuses.
fn ask(mut answerer: Answerer) {
    let mut line = String::new();
    let digits: String = match io::stdin().read_line(&mut line) {
        // Devices show them in two groups.
        Ok(_) => line.chars().filter(|c| !c.is_whitespace()).collect(),
        Err(_) => String::new(),
    };
    let six = digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_digit());
    let verdict = if six {
        Verdict::Digits(digits)
    } else {
        Verdict::No
    };
    // When the program is gone, the other thread says so.
    let _ = answerer.send(&verdict);
}
