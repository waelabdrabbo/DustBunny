//! Bounded process execution for runtime probes and cleanup commands.
//!
//! Every call names an absolute program resolved by [`super::ToolPaths`] and
//! an argument array built from typed operations; nothing goes through a
//! shell. A program that outlives its timeout is killed and reported as
//! [`Error::Busy`], so a hung daemon never stalls the caller.

use crate::debloat::runner::CommandOutput;
use crate::{Error, Result};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub trait TimedRunner: Send + Sync {
    fn run(&self, program: &Path, args: &[String], timeout: Duration) -> Result<CommandOutput>;
}

pub type SharedTimedRunner = Arc<dyn TimedRunner>;

#[derive(Default)]
pub struct SystemTimedRunner;

impl TimedRunner for SystemTimedRunner {
    fn run(&self, program: &Path, args: &[String], timeout: Duration) -> Result<CommandOutput> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|err| {
            Error::Io(std::io::Error::new(
                err.kind(),
                format!("cannot run {}: {err}", program.display()),
            ))
        })?;
        let stdout = child.stdout.take().map(drain);
        let stderr = child.stderr.take().map(drain);
        let deadline = Instant::now() + timeout;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Busy(format!(
                    "{} did not finish within {} s",
                    program.display(),
                    timeout.as_secs()
                )));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let collect = |handle: Option<std::thread::JoinHandle<Vec<u8>>>| {
            handle
                .and_then(|handle| handle.join().ok())
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default()
        };
        Ok(CommandOutput {
            success: status.success(),
            code: status.code().unwrap_or(-1),
            stdout: collect(stdout),
            stderr: collect(stderr),
        })
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

pub fn system_timed_runner() -> SharedTimedRunner {
    Arc::new(SystemTimedRunner)
}

/// A scripted runner for tests keyed by `program-file-name|args`. Unknown
/// invocations fail, and every call is recorded.
#[cfg(test)]
pub struct ScriptedRunner {
    pub calls: std::sync::Mutex<Vec<(String, Vec<String>)>>,
    responses: std::collections::HashMap<String, Result<CommandOutput>>,
}

#[cfg(test)]
impl ScriptedRunner {
    pub fn new(responses: Vec<(&str, Result<CommandOutput>)>) -> Arc<Self> {
        Arc::new(Self {
            calls: std::sync::Mutex::new(Vec::new()),
            responses: responses
                .into_iter()
                .map(|(key, output)| (key.to_owned(), output))
                .collect(),
        })
    }

    pub fn ok(stdout: &str) -> Result<CommandOutput> {
        Ok(CommandOutput {
            success: true,
            code: 0,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        })
    }

    pub fn calls(&self) -> Vec<(String, Vec<String>)> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
impl TimedRunner for ScriptedRunner {
    fn run(&self, program: &Path, args: &[String], _timeout: Duration) -> Result<CommandOutput> {
        let name = program
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Ok(mut calls) = self.calls.lock() {
            calls.push((name.clone(), args.to_vec()));
        }
        let key = format!("{name}|{}", args.join(" "));
        match self.responses.get(&key) {
            Some(Ok(output)) => Ok(output.clone()),
            Some(Err(err)) => Err(Error::Busy(err.to_string())),
            None => Ok(CommandOutput::failure(127, format!("unscripted: {key}"))),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn kills_a_program_that_outlives_its_timeout() {
        let started = Instant::now();
        let outcome = SystemTimedRunner.run(
            Path::new("/bin/sleep"),
            &["5".to_owned()],
            Duration::from_millis(200),
        );
        assert!(matches!(outcome, Err(Error::Busy(_))));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn captures_output_of_a_finished_program() {
        let output = SystemTimedRunner
            .run(
                Path::new("/bin/echo"),
                &["hello".to_owned()],
                Duration::from_secs(5),
            )
            .expect("echo runs");
        assert!(output.success);
        assert_eq!(output.stdout.trim(), "hello");
    }
}
