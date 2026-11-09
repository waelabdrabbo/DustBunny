//! Process execution used by the platform debloat modules.
//!
//! Executors only call this with a closed set of absolute programs and
//! arguments built from validated catalog constants. Tests substitute a fake
//! runner so the real system is never modified.

use crate::{Error, Result};
#[cfg(test)]
use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn failure(code: i32, stderr: impl Into<String>) -> Self {
        Self {
            success: false,
            code,
            stdout: String::new(),
            stderr: stderr.into(),
        }
    }

    pub fn combined(&self) -> String {
        let stderr = self.stderr.trim();
        let stdout = self.stdout.trim();
        match (stderr.is_empty(), stdout.is_empty()) {
            (false, false) => format!("{stderr}; {stdout}"),
            (false, true) => stderr.to_owned(),
            (true, false) => stdout.to_owned(),
            (true, true) => format!("command exited with status {}", self.code),
        }
    }
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput>;
}

#[derive(Default)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput> {
        let mut command = Command::new(program);
        command.args(args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let output = command.output().map_err(|err| {
            Error::Io(std::io::Error::new(
                err.kind(),
                format!("cannot run {program}: {err}"),
            ))
        })?;
        Ok(CommandOutput {
            success: output.status.success(),
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

pub type SharedRunner = Arc<dyn CommandRunner>;

pub fn system_runner() -> SharedRunner {
    Arc::new(SystemRunner)
}

/// A scripted runner for tests. It records every invocation and returns queued
/// outputs in order. An empty queue returns a successful empty result.
#[cfg(test)]
pub struct TestRunner {
    pub calls: Mutex<Vec<(String, Vec<String>)>>,
    pub responses: Mutex<Vec<CommandOutput>>,
    pub mapped: Mutex<HashMap<String, CommandOutput>>,
}

#[cfg(test)]
impl TestRunner {
    pub fn new(responses: Vec<CommandOutput>) -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            responses: Mutex::new(responses),
            mapped: Mutex::new(HashMap::new()),
        })
    }

    pub fn mapped(responses: Vec<(String, CommandOutput)>) -> Arc<Self> {
        let mut mapped = HashMap::new();
        for (key, output) in responses {
            mapped.insert(key, output);
        }
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            responses: Mutex::new(Vec::new()),
            mapped: Mutex::new(mapped),
        })
    }

    pub fn calls(&self) -> Vec<(String, Vec<String>)> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }

    pub fn push(&self, output: CommandOutput) {
        if let Ok(mut responses) = self.responses.lock() {
            responses.push(output);
        }
    }
}

#[cfg(test)]
impl CommandRunner for TestRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<CommandOutput> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push((program.to_owned(), args.to_vec()));
        }
        let key = format!("{program}|{}", args.join(" "));
        if let Ok(mapped) = self.mapped.lock()
            && let Some(output) = mapped.get(&key)
        {
            return Ok(output.clone());
        }
        let mut responses = self
            .responses
            .lock()
            .map_err(|_| Error::internal("test runner lock poisoned"))?;
        if responses.is_empty() {
            return Ok(CommandOutput {
                success: true,
                code: 0,
                stdout: String::new(),
                stderr: String::new(),
            });
        }
        Ok(responses.remove(0))
    }
}
