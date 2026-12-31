//! A terminal, which `script` of util-linux gives.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};

use super::fixture::{Fixture, test_tool};
use super::process::{LIMIT, Running, until};

/// The number of the terminal of a process. The files of a process that protects
/// its memory are closed, but each process can read its state.
fn terminal_of(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name before the last `)` can hold any sign.
    let device = stat.rsplit_once(')')?.1.split_whitespace().nth(4)?;
    let device: u64 = device.parse().ok()?;
    (device != 0).then(|| rustix::fs::minor(device))
}

/// A command in a terminal.
pub struct Terminal {
    process: Running,
    input: ChildStdin,
    output: PathBuf,
}

impl Terminal {
    /// Starts the program with arguments that need no quotes.
    pub fn start(fx: &Fixture, args: &[&str]) -> Self {
        Self::shell(fx, &format!("exec \"$AB\" {}", args.join(" ")))
    }

    /// Starts a line of a shell.
    pub fn shell(fx: &Fixture, line: &str) -> Self {
        let output = fx.new_log("terminal");
        let script = test_tool("script");
        let command = [
            script.to_str().unwrap(),
            "--quiet",
            "--return",
            "--command",
            line,
            "/dev/null",
        ];
        let mut child = fx
            .start(&command)
            .command()
            .stdin(Stdio::piped())
            .stdout(File::create(&output).expect("a log"))
            .stderr(Stdio::inherit())
            .spawn()
            .expect("script starts");
        let input = child.stdin.take().expect("a pipe");
        Self {
            process: Running(child),
            input,
            output,
        }
    }

    /// What the terminal shows so far.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&fs::read(&self.output).expect("the output")).into_owned()
    }

    /// Waits until the terminal shows a text.
    pub fn wait_for(&mut self, text: &str) {
        self.wait_for_one(&[text]);
    }

    /// Waits until the program shows one of the texts.
    pub fn wait_for_one(&mut self, texts: &[&str]) {
        until(
            LIMIT,
            &format!("the terminal shows one of {texts:?}"),
            || {
                assert!(
                    self.process.ended().is_none(),
                    "the program ended early: {}",
                    self.text()
                );
                let shown = self.text().to_lowercase();
                texts
                    .iter()
                    .any(|text| shown.contains(&text.to_lowercase()))
                    .then_some(())
            },
        );
    }

    /// Runs `stty` on the terminal, and returns what it printed.
    fn stty(&self, args: &[&str]) -> Option<String> {
        let child = self.process.0.id();
        let children = fs::read_to_string(format!("/proc/{child}/task/{child}/children")).ok()?;
        let program = children.split_whitespace().next()?.parse().ok()?;
        // Before the program has its own terminal, it has the one of the test.
        let terminal = terminal_of(program).filter(|&own| Some(own) != terminal_of(child))?;
        let output = Command::new("stty")
            .arg("-F")
            .arg(format!("/dev/pts/{terminal}"))
            .args(args)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        output.status.success().then_some(text)
    }

    /// Waits until the program turned the echo of the terminal off.
    pub fn wait_for_no_echo(&mut self) {
        until(LIMIT, "the terminal has no echo", || {
            assert!(
                self.process.ended().is_none(),
                "the program ended early: {}",
                self.text()
            );
            self.stty(&["-a"])?
                .split_whitespace()
                .any(|word| word == "-echo")
                .then_some(())
        });
    }

    /// Changes the size of the window.
    pub fn resize(&self, rows: u16, columns: u16) {
        let size = [rows, columns].map(|count| count.to_string());
        self.stty(&["rows", &size[0], "columns", &size[1]])
            .expect("the terminal takes a size");
    }

    pub fn type_line(&mut self, text: &str) {
        self.type_keys(&format!("{text}\n"));
    }

    /// Types the text with no end of a line.
    pub fn type_keys(&mut self, text: &str) {
        self.input
            .write_all(text.as_bytes())
            .and_then(|()| self.input.flush())
            .expect("the terminal takes the text");
    }

    /// Waits for the end, and returns the exit code with the whole output.
    pub fn end(mut self) -> (i32, String) {
        let status = self.process.wait(LIMIT * 2);
        (status.code().expect("an exit code"), self.text())
    }
}
