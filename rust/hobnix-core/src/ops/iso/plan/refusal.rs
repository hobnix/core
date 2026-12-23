//! The refusals of the plan of an image, with the codes of scripts/lib/error-codes.tsv. The front end reads the code from the cause of the error.

use crate::Error;
use std::fmt;

/// A refusal that has a code of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsoRefusal {
    /// The action is neither `add` nor `remove` (`action.unknown`).
    ActionUnknown,
    /// The name is not a usable image name (`name.invalid`).
    NameInvalid,
    /// No such image is in the library (`iso.not-found`).
    NotFound,
    /// An instance has the image attached (`iso.attached`).
    Attached,
    /// `--confirm` was given to an add (`iso.option-misplaced`).
    OptionMisplaced,
    /// The URL is not valid (`iso.url-invalid`).
    UrlInvalid,
    /// The URL names this server (`iso.url-local`).
    UrlLocal,
    /// The path is not valid (`iso.path-invalid`).
    PathInvalid,
    /// No file is at the path (`iso.file-missing`).
    FileMissing,
    /// The file cannot be read (`iso.file-unreadable`).
    FileUnreadable,
    /// The file is in the library already (`iso.in-library`).
    InLibrary,
    /// The source is neither a path nor an http(s) URL (`iso.source-invalid`).
    SourceInvalid,
    /// An image of that name is in the library (`iso.exists`).
    Exists,
    /// A checksum and `--no-checksum` were both given (`iso.checksum-conflict`).
    ChecksumConflict,
    /// The checksum is not valid (`iso.checksum-invalid`).
    ChecksumInvalid,
    /// There is not enough room for the image (`iso.no-room`).
    NoRoom,
    /// The name typed to confirm a removal is not the name of the image (`confirm.missing`).
    ConfirmMissing,
    /// The image or its checksum record could not be deleted (`iso.delete-failed`).
    DeleteFailed,
}

impl IsoRefusal {
    /// The code of the refusal.
    pub fn code(self) -> &'static str {
        match self {
            IsoRefusal::ActionUnknown => "action.unknown",
            IsoRefusal::NameInvalid => "name.invalid",
            IsoRefusal::NotFound => "iso.not-found",
            IsoRefusal::Attached => "iso.attached",
            IsoRefusal::OptionMisplaced => "iso.option-misplaced",
            IsoRefusal::UrlInvalid => "iso.url-invalid",
            IsoRefusal::UrlLocal => "iso.url-local",
            IsoRefusal::PathInvalid => "iso.path-invalid",
            IsoRefusal::FileMissing => "iso.file-missing",
            IsoRefusal::FileUnreadable => "iso.file-unreadable",
            IsoRefusal::InLibrary => "iso.in-library",
            IsoRefusal::SourceInvalid => "iso.source-invalid",
            IsoRefusal::Exists => "iso.exists",
            IsoRefusal::ChecksumConflict => "iso.checksum-conflict",
            IsoRefusal::ChecksumInvalid => "iso.checksum-invalid",
            IsoRefusal::NoRoom => "iso.no-room",
            IsoRefusal::ConfirmMissing => "confirm.missing",
            IsoRefusal::DeleteFailed => "iso.delete-failed",
        }
    }

    /// The error of a refusal: the reason and this code as its cause.
    pub(crate) fn refused(self, reason: impl Into<String>) -> Error {
        Error::refused(reason.into()).because(self)
    }
}

impl fmt::Display for IsoRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for IsoRefusal {}
