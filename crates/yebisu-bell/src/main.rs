use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1).peekable();
    // Claude Code waits for its hooks, so they come before everything else and
    // start neither a runtime nor read a setting.
    if arguments.next_if(|word| word == "hook").is_some() {
        return yebisu_bell::hook::main(arguments);
    }
    yebisu_bell::cli::main(arguments)
}
