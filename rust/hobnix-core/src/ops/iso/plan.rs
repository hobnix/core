//! `iso plan`: what adding an image to the ISO library or removing one would do, the read of `hs sys iso plan add|remove ...`
//! (`plan` of scripts/iso-change.sh): `status ok`, the heading, the steps, warnings and notes, the name to type for a removal, `long`. A plan
//! that still needs the checksum answers `status needs` (the program ends with 2). A refusal carries its code. Nothing is written or created;
//! the only network request is the one that asks a server how big the image is (`curl -sIL`, as the script does).

mod checksum;
mod human;
mod refusal;
mod source;

pub use refusal::IsoRefusal;

use self::source::{Kind, check, derived_name, is_valid_name};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::{Host, IsoImage};
use serde::{Deserialize, Serialize};

/// The operation `iso plan`.
pub(crate) struct IsoPlan;

/// The words of a plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IsoPlanInput {
    /// `add` or `remove`.
    pub(crate) action: String,
    /// A file or URL to add, or the name of the image to remove.
    pub(crate) source: String,
    /// The name of the image in the library, for an add.
    #[serde(default)]
    pub(crate) name: Option<String>,
    /// The checksum to verify the image with, for an add.
    #[serde(default)]
    pub(crate) checksum: Option<String>,
    /// Add without a checksum.
    #[serde(default)]
    pub(crate) no_checksum: bool,
    /// The name typed to confirm a removal; a plan asks for none, and an add refuses it.
    #[serde(default)]
    pub(crate) confirm: Option<String>,
}

/// The lines of the answer, ended by newlines.
pub(crate) struct PlanLines(String);

impl SysLines for PlanLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for IsoPlan {
    type Input = IsoPlanInput;
    type Output = PlanLines;

    const DECLARATION: Declaration = Declaration {
        name: "iso plan",
        summary: "What adding an image to the ISO library or removing one would do",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "action",
            kind: FieldKind::Text,
            help: "add or remove",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "source",
            kind: FieldKind::Text,
            help: "A file on this server or an http(s) URL to add, or the name of the image to remove",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "The name of the image in the library, ending in .iso",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "checksum",
            kind: FieldKind::Text,
            help: "The SHA-256 or SHA-512 of the image",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "no_checksum",
            kind: FieldKind::Boolean,
            help: "Add without a checksum to compare",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "confirm",
            kind: FieldKind::Text,
            help: "The name typed again; a plan ignores it",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &IsoPlanInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &IsoPlanInput, host: &Host) -> Result<PlanLines> {
        match input.action.as_str() {
            "remove" => remove_lines(&input.source, host).map(PlanLines),
            "add" => add_lines(input, host).map(PlanLines),
            _ => Err(IsoRefusal::ActionUnknown.refused("unknown action (add or remove)")),
        }
    }
}

/// The checks of a removal, in the order of the script: a usable name, an image of that name, and no instance that has it attached.
pub(super) fn check_removal(name: &str, host: &Host) -> Result<IsoImage> {
    if !is_valid_name(name) {
        return Err(IsoRefusal::NameInvalid.refused(format!("invalid image name '{name}'")));
    }
    let images = host.iso().images()?;
    let Some(image) = images.iter().find(|image| image.name == name) else {
        return Err(IsoRefusal::NotFound
            .refused(format!("There is no image called '{name}' in the library.")));
    };
    if !image.used_by.is_empty() {
        return Err(IsoRefusal::Attached.refused(format!(
            "'{name}' is attached to {}. Detach it there first.",
            image.used_by.join(",")
        )));
    }
    Ok(image.clone())
}

fn remove_lines(name: &str, host: &Host) -> Result<String> {
    check_removal(name, host)?;
    Ok(format!(
        "status\tok\nheading\tremove {name} from the ISO library\nstep\tdelete the image file and its checksum record\n\
         danger\t{name} is deleted for good. Download it again to get it back.\n\
         confirm_name\t{name}\ncommand\ths iso remove {name}\nlong\tno\n"
    ))
}

/// The refusals of the name and of the library: `iso_valid_name` and an image of that name already there.
fn checked_name(input: &IsoPlanInput, host: &Host) -> Result<String> {
    let name = input
        .name
        .as_deref()
        .filter(|given| !given.is_empty())
        .unwrap_or_else(|| derived_name(&input.source));
    if !is_valid_name(name) {
        return Err(IsoRefusal::NameInvalid.refused(format!(
            "'{name}' is not a usable image name: letters, digits, . _ - and it ends in .iso (use --name)"
        )));
    }
    if host.iso().exists(name)? {
        return Err(IsoRefusal::Exists.refused(format!(
            "There is an image called '{name}' in the library already. Remove it first or use --name."
        )));
    }
    Ok(name.to_string())
}

/// What the plan needs of the checksum: the parsed one, `None` for an add without one, or the answer that asks for it.
fn wanted_checksum(
    input: &IsoPlanInput,
) -> Result<std::result::Result<Option<checksum::Checksum>, String>> {
    match input.checksum.as_deref().filter(|given| !given.is_empty()) {
        Some(given) => {
            if input.no_checksum {
                return Err(IsoRefusal::ChecksumConflict
                    .refused("give --checksum or --no-checksum, not both"));
            }
            Ok(Ok(Some(checksum::parse(given)?)))
        }
        None if input.no_checksum => Ok(Ok(None)),
        None => Ok(Err("status\tneeds\nneeds\tchecksum\n".to_string())),
    }
}

/// The refusal of an image that does not fit: its size against the free room of the library folder.
fn check_room(size: u64, host: &Host) -> Result<()> {
    if let Some(free) = host
        .iso()
        .free_bytes()?
        .filter(|free| size > 0 && size > *free)
    {
        let dir = host.iso().dir()?;
        return Err(IsoRefusal::NoRoom.refused(format!(
            "Not enough room in {}: the image needs {} and {} are free. Change the folder with the setting isoDir.",
            dir.display(),
            human::iec(size),
            human::iec(free)
        )));
    }
    Ok(())
}

fn add_lines(input: &IsoPlanInput, host: &Host) -> Result<String> {
    if input
        .confirm
        .as_deref()
        .is_some_and(|typed| !typed.is_empty())
    {
        return Err(IsoRefusal::OptionMisplaced.refused("--confirm belongs to remove"));
    }
    let arg = input.source.as_str();
    let kind = check(arg, host)?;
    let name = checked_name(input, host)?;
    let checksum = match wanted_checksum(input)? {
        Ok(checksum) => checksum,
        Err(needs) => return Ok(needs),
    };
    let size = match kind {
        Kind::Path => host.iso().source_file(arg)?.bytes,
        Kind::Url => host.iso().remote_size(arg)?,
    };
    check_room(size, host)?;
    let dir = host.iso().dir()?;
    Ok(add_text(
        arg,
        &name,
        kind,
        size,
        checksum.as_ref(),
        &dir.display().to_string(),
    ))
}

/// The plan of an add that was allowed.
fn add_text(
    arg: &str,
    name: &str,
    kind: Kind,
    size: u64,
    checksum: Option<&checksum::Checksum>,
    dir: &str,
) -> String {
    let human = if size > 0 {
        format!(" ({})", human::iec(size))
    } else {
        String::new()
    };
    let verb = if kind == Kind::Url {
        "download"
    } else {
        "copy"
    };
    let check = match checksum {
        Some(sum) => format!(
            "step\tverify the {} checksum; a wrong one deletes the file and fails the job\n",
            sum.algorithm
        ),
        None => "step\tcompute the SHA-256 and show it\nwarn\tNo checksum was given: nothing is verified. Compare the computed SHA-256 with the one on the download page before you install from it.\n".to_string(),
    };
    let plain = if arg.starts_with("http://") {
        "warn\tThis is a plain HTTP address: the download can be changed on the way. Prefer HTTPS and check the checksum.\n"
    } else {
        ""
    };
    let option = checksum.map_or_else(
        || " --no-checksum".to_string(),
        |sum| format!(" --checksum {}", sum.want),
    );
    [
        &format!("status\tok\nheading\tadd {name} to the ISO library\n"),
        &format!("step\t{verb} {arg}{human} into {dir}\n"),
        "step\tcheck that it is an ISO image\n",
        &check,
        plain,
        "note\tThe download is a background job; stopping it removes the partial file.\n",
        &format!("command\ths iso add {arg}{option}\nlong\tyes\n"),
    ]
    .concat()
}

#[cfg(test)]
mod tests;
