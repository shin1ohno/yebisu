"""Small real projects: git repositories with tests that fail or pass."""
import os
import subprocess
import textwrap


def git(folder, *arguments):
    subprocess.run(["git", "-C", folder, *arguments], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def repository(folder):
    os.makedirs(folder, exist_ok=True)
    git(folder, "init", "-q", "-b", "main")
    git(folder, "config", "user.name", "Night")
    git(folder, "config", "user.email", "night@example.invalid")


def put(folder, path, text):
    path = os.path.join(folder, path)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as out:
        out.write(textwrap.dedent(text).lstrip("\n"))


def commit(folder, message):
    git(folder, "add", "-A")
    git(folder, "commit", "-q", "-m", message)


BROKEN = "text.split(',').map(str::trim).filter(|word| word.len() > 1).collect()"
FIXED = "text.split(',').map(str::trim).filter(|word| !word.is_empty()).collect()"


def library(name, body, tests):
    """The source of a crate whose tests pass only with the body `FIXED`."""
    checks = "\n".join(
        f'''
    #[test]
    fn splits_{number}() {{
        assert_eq!(crate::words("a{number}, bb").len(), 2);
    }}'''
        for number in range(tests - 1)
    )
    return f"""//! {name}
pub fn words(text: &str) -> Vec<&str> {{
    {body}
}}

#[cfg(test)]
mod tests {{{checks}

    #[test]
    fn keeps_short_words() {{
        assert_eq!(crate::words("a, b,, c"), ["a", "b", "c"]);
    }}
}}
"""


def rust(folder, name, tests, fixed=False):
    repository(folder)
    put(folder, "Cargo.toml", f"""
        [package]
        name = "{name}"
        version = "0.1.0"
        edition = "2021"
        [workspace]
        """)
    put(folder, ".gitignore", "target\n")
    put(folder, "src/lib.rs", library(name, FIXED if fixed else BROKEN, tests))
    commit(folder, "Start")


def python(folder, tests, failing):
    repository(folder)
    put(folder, "store.py", "def add(a, b):\n    return a + b\n")
    body = "from store import add\n"
    for number in range(tests):
        wanted = number + 1 + (1 if number < failing else 0)
        body += f"\ndef test_add_{number}():\n    assert add({number}, 1) == {wanted}\n"
    put(folder, "test_store.py", body)
    commit(folder, "Start")


def golang(folder, failing):
    repository(folder)
    put(folder, "go.mod", "module example.invalid/clock\n\ngo 1.21\n")
    put(folder, "clock.go", "package clock\n\nfunc Next(hour int) int { return (hour + 1) % 24 }\n")
    wanted = 24 if failing else 0
    put(folder, "clock_test.go", f"""
        package clock

        import "testing"

        func TestNext(t *testing.T) {{
        	if got := Next(23); got != {wanted} {{
        		t.Fatalf("Next(23) = %d", got)
        	}}
        }}
        """)
    commit(folder, "Start")
