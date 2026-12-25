//! The files a command names: secrets it reads, places it writes to, and files
//! that hold something downloaded.

use super::{
    Risk,
    args::Args,
    command::{Call, base, is_assignment},
    path,
    tables::{FETCHERS, OUTPUTS, READERS, WRITERS},
};

/// The last part of a path or of an address.
pub(super) fn name(file: &str) -> &str {
    let file = if file.contains("://") {
        file.split(['?', '#']).next().unwrap_or_default()
    } else {
        file
    };
    file.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
}

/// Programs that only tell that a file is there, or repeat its name.
const NAMERS: &[&str] = &[
    // keep-sorted start
    "[", "[[", "basename", "dirname", "du", "echo", "ls", "printf", "readlink", "realpath", "stat",
    "test",
    // keep-sorted end
];

/// Files and folders that an option of `program` names as the place to write.
fn outputs<'a>(program: &str, args: Args<'a>) -> impl Iterator<Item = &'a str> {
    let known = OUTPUTS
        .iter()
        .find(|output| output.programs.contains(&program));
    known
        .into_iter()
        .flat_map(move |output| args.values(output.letters, output.names))
}

impl Call<'_> {
    /// Anything that names a file of this program's own folder. A copy of it is
    /// worth more than any one key, so every program counts, a `cd` too.
    pub fn own_folder(self) -> Option<Risk> {
        let own = &self.scene.own;
        let named = |file: &str| {
            // `--file=x`, `if=x`, `field=@x`, `host:x`.
            let last = file.rsplit(['=', '@', ':']).next().unwrap_or_default();
            own.risk(file).or_else(|| own.risk(last))
        };
        let mut writes = self.simple.writes.iter();
        let mut reads = self.simple.reads.iter();
        let written = writes.find_map(|file| own.write_risk(&file.text));
        written
            .or_else(|| reads.find_map(|file| named(&file.text)))
            .or_else(|| {
                let mut words = self.words.iter().map(|word| word.text.as_str());
                let program = words.find(|word| !is_assignment(word)).map(base)?;
                if NAMERS.contains(&program.as_str()) {
                    return None;
                }
                let writes = WRITERS.contains(&program.as_str());
                words.find_map(|word| {
                    named(word).or_else(|| writes.then(|| own.write_risk(word)).flatten())
                })
            })
    }

    /// Files behind `<` and `>`.
    pub fn redirected(self) -> Option<Risk> {
        let writes = self.simple.writes.iter();
        let mut reads = self.simple.reads.iter();
        writes
            .map(|file| file.text.as_str())
            .find_map(path::write_risk)
            .or_else(|| {
                reads
                    .any(|file| path::is_secret(&file.text))
                    .then_some(Risk::Secret)
            })
    }

    /// Remembers the files into which this command puts something downloaded or
    /// decoded. Running one of them later is running something unseen.
    pub fn note_fetched(self) {
        let mut others = self.upstream.iter().chain(self.within);
        if !(self.own.fetches || others.any(|marks| marks.fetches)) {
            return;
        }
        for file in &self.simple.writes {
            self.scene.fetch(&file.text);
        }
        let place = |known: &[&str]| {
            let at = self
                .words
                .iter()
                .position(|word| known.contains(&base(&word.text).as_str()))?;
            let program = base(&self.words[at].text);
            Some((program, Args(&self.words[at + 1..])))
        };
        if let Some((_, args)) = place(&["tee"]) {
            for file in args.words(&[]) {
                self.scene.fetch(file);
            }
        }
        let Some((program, args)) = place(FETCHERS) else {
            return;
        };
        for file in outputs(&program, args) {
            self.scene.fetch(file);
        }
        // Without a name of its own the file is called like its address.
        let by_address = match program.as_str() {
            "wget" => !(args.short("O") || args.long("--output-document")),
            "curl" => args.short("O") || args.long("--remote-name-all"),
            "aria2c" => true,
            _ => false,
        };
        for word in args
            .0
            .iter()
            .filter(|word| by_address && word.text.contains('/'))
        {
            self.scene.fetch(&word.text);
        }
    }

    /// Files named in the arguments.
    pub fn files(self, name: &str, args: Args<'_>) -> Option<Risk> {
        let mut files: Vec<&str> = Vec::new();
        let mut options = args.0.iter().map(|word| word.text.as_str());
        while let Some(word) = options.next() {
            if matches!(name, "scp" | "sftp") && word == "-i" {
                // The key to log in with is used, not copied.
                options.next();
                continue;
            }
            // `--file=x`, `field=@x`, `host:x`.
            let word = word.rsplit(['=', '@', ':']).next().unwrap_or_default();
            files.push(word);
        }
        if READERS.contains(&name) {
            let pattern = matches!(
                name,
                "grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack" | "sed"
            ) || matches!(name, "awk" | "gawk" | "jq" | "yq");
            let first = args.0.iter().position(|word| !word.text.starts_with('-'));
            let read = files.iter().enumerate();
            let mut read = read.filter(|(at, _)| !(pattern && Some(*at) == first));
            if read.any(|(_, file)| path::is_secret(file)) {
                return Some(Risk::Secret);
            }
        }
        // With `tar -c` the folder of `-C` is only read.
        let unpacks = args.short("x")
            || args.long("--extract")
            || args.0.first().is_some_and(|word| word.text.contains('x'));
        if (!name.ends_with("tar") || unpacks)
            && let Some(risk) = outputs(name, args).find_map(path::write_risk)
        {
            return Some(risk);
        }
        let in_place = matches!(name, "sed" | "gsed" | "perl" | "ruby")
            && args.0.iter().any(|word| {
                let option = word.text.as_str();
                option.starts_with("-i") || option.starts_with("--in-place") || option == "-pi"
            });
        if in_place || WRITERS.contains(&name) {
            return files.iter().find_map(|file| path::write_risk(file));
        }
        if matches!(name, "cp" | "ln" | "install" | "scp" | "rsync" | "ditto") {
            return files.last().and_then(|file| path::write_risk(file));
        }
        None
    }
}
