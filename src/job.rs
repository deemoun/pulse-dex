// SPDX-License-Identifier: GPL-3.0-only
use crate::{Error, Result};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Clone for a GUI stop button. Create a new token for each independent job.
#[derive(Clone, Default, Debug)]
pub struct CancellationToken(Arc<AtomicBool>);
impl CancellationToken {
    /// Request cancellation from any thread.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed)
    }
    /// Whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Current processing stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Phase {
    /// Rendering Java-like class views.
    Java,
    /// Indexing class definitions and symbolic references.
    Navigation,
    /// Reading the class index or class bodies for search.
    Search,
    /// Processing the older input.
    Before,
    /// Processing the newer input.
    After,
    /// Comparing class and method fingerprints.
    Compare,
    /// Writing Smali to disk.
    Decode,
    /// Assembling a Smali directory.
    Build,
}

/// Owned event suitable for sending over a GUI channel.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Progress {
    /// Which operation is running.
    pub phase: Phase,
    /// DEX entry or build stage. Counts restart for each DEX.
    pub item: String,
    /// Completed classes or completed build phases.
    pub completed: usize,
    /// Total classes in this DEX or number of build phases.
    pub total: usize,
}

/// Synchronous operations. Create on a worker thread and forward events to the GUI.
/// Cancellation is cooperative at batch and phase boundaries.
pub struct Job<'a> {
    pub(crate) token: CancellationToken,
    report: Box<dyn FnMut(Progress) + Send + 'a>,
}
impl Default for Job<'_> {
    fn default() -> Self {
        Self::new(CancellationToken::default(), |_| {})
    }
}
impl<'a> Job<'a> {
    /// Attach an external cancellation handle and a synchronous progress listener.
    pub fn new(token: CancellationToken, report: impl FnMut(Progress) + Send + 'a) -> Self {
        Self {
            token,
            report: Box::new(report),
        }
    }
    pub(crate) fn check(&self) -> Result<()> {
        if self.token.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    pub(crate) fn event(
        &mut self,
        phase: Phase,
        item: &str,
        completed: usize,
        total: usize,
    ) -> Result<()> {
        self.check()?;
        (self.report)(Progress {
            phase,
            item: item.into(),
            completed,
            total,
        });
        self.check()
    }
}

impl Job<'_> {
    /// Assemble a directory with cancellation checks between phases.
    /// Once the output write begins it runs to completion.
    pub fn build(
        &mut self,
        options: &crate::BuildOptions,
        src: impl AsRef<std::path::Path>,
        dest: impl AsRef<std::path::Path>,
    ) -> Result<()> {
        self.build_with_mode(options, src, dest, crate::BuildMode::default())
    }

    /// Like [Self::build], selecting the assembly strategy per Smali directory.
    pub fn build_with_mode(
        &mut self,
        options: &crate::BuildOptions,
        src: impl AsRef<std::path::Path>,
        dest: impl AsRef<std::path::Path>,
        mode: crate::BuildMode,
    ) -> Result<()> {
        use std::io::Write;
        self.event(Phase::Build, "Start", 0, 5)?;
        let mut done = 0;
        let bytes = options.folder_bytes(src.as_ref(), mode, |phase| {
            done += 1;
            self.event(Phase::Build, phase, done, 5)
        })?;
        std::fs::File::create_new(dest)?.write_all(&bytes)?;
        (self.report)(Progress {
            phase: Phase::Build,
            item: "Write DEX".into(),
            completed: 5,
            total: 5,
        });
        Ok(())
    }
}
