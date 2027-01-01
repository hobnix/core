//! What a program reads and where its error output goes (ADR 0036 SA6).

use crate::Secret;
use std::fs::File;
use std::process::Stdio;

/// What a program reads. A secret reaches a program this way only.
#[derive(Debug)]
pub(crate) enum Stdin<'a> {
    /// Nothing: the program reads an end of file.
    Closed,
    /// The terminal (or whatever this process reads).
    Terminal,
    /// This text, then the end of the input.
    Secret(&'a Secret),
    /// An open file of this process, such as a held lock the program shall keep.
    Handed(&'a File),
}

/// Where error output goes that the runner does not keep, so that no error can show it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Stderr {
    Dropped,
    /// To the terminal (or wherever this process writes its errors).
    Terminal,
}

/// What a program reads and where its error output goes. The two are one choice, so that the runner cannot be asked to keep the
/// error output of a program that is given a secret: such text could repeat it.
#[derive(Debug)]
pub(crate) enum Streams<'a> {
    /// The program reads nothing, and its error output is kept in [`Finished::stderr`]. Only for a program whose error output
    /// cannot hold a secret.
    KeptErrors,
    /// The error output is not kept.
    Unkept { stdin: Stdin<'a>, stderr: Stderr },
    /// The program reads this secret. Its error output is kept, but only as one line that has every one of `masks` (and what stands for
    /// it: encoded forms, the parts of an address) taken out, and addresses and long tokens hidden: [`Finished::stderr`] holds that line,
    /// never what the program wrote.
    SecretScrubbed {
        stdin: &'a Secret,
        masks: &'a [Secret],
    },
}

impl Streams<'_> {
    pub(super) fn input(&self) -> Stdio {
        match self {
            Streams::KeptErrors
            | Streams::Unkept {
                stdin: Stdin::Closed,
                ..
            } => Stdio::null(),
            Streams::Unkept {
                stdin: Stdin::Terminal,
                ..
            } => Stdio::inherit(),
            // a descriptor that cannot be copied gives the program nothing: it then finds the lock taken and refuses
            Streams::Unkept {
                stdin: Stdin::Handed(file),
                ..
            } => file.try_clone().map_or_else(|_| Stdio::null(), Stdio::from),
            Streams::SecretScrubbed { .. }
            | Streams::Unkept {
                stdin: Stdin::Secret(_),
                ..
            } => Stdio::piped(),
        }
    }

    pub(super) fn errors(&self) -> Stdio {
        match self {
            Streams::KeptErrors | Streams::SecretScrubbed { .. } => Stdio::piped(),
            Streams::Unkept {
                stderr: Stderr::Dropped,
                ..
            } => Stdio::null(),
            Streams::Unkept {
                stderr: Stderr::Terminal,
                ..
            } => Stdio::inherit(),
        }
    }

    /// What is written to the program.
    pub(super) fn secret(&self) -> Option<&Secret> {
        match self {
            Streams::Unkept {
                stdin: Stdin::Secret(secret),
                ..
            } => Some(secret),
            Streams::SecretScrubbed { stdin, .. } => Some(stdin),
            Streams::KeptErrors | Streams::Unkept { .. } => None,
        }
    }
}
