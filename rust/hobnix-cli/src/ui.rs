//! The one place that decides how a line looks on a terminal (ADR 0033 D4, docs/CLI-DESIGN.md). Commands call these components and never
//! write their own indents, marks or colours. It follows scripts/lib/ui.sh in its plain form (no gum, no colour): the same lines
//! as `hs` prints with `HS_PLAIN=1` or into a pipe. The coloured form belongs here too, behind the same calls.

use std::io::{self, Write};

/// Writes the components to `out`.
pub(crate) struct Ui<'a> {
    out: &'a mut dyn Write,
}

impl<'a> Ui<'a> {
    pub(crate) fn new(out: &'a mut dyn Write) -> Self {
        Ui { out }
    }

    /// `help_usage`: the usage line at the head of a help text.
    pub(crate) fn help_usage(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.out, "{text}")
    }

    /// `help_section`: a blank line, then the heading.
    pub(crate) fn help_section(&mut self, heading: &str) -> io::Result<()> {
        writeln!(self.out)?;
        writeln!(self.out, "{heading}")
    }

    /// `help_item`: a list entry with its description indented underneath. With `arguments` (even an empty text) the command is followed
    /// by a space and the arguments, as `help_item` of ui.sh prints them when it gets a third argument.
    pub(crate) fn help_item(
        &mut self,
        command: &str,
        description: &str,
        arguments: Option<&str>,
    ) -> io::Result<()> {
        match arguments {
            Some(arguments) => writeln!(self.out, "  {command} {arguments}")?,
            None => writeln!(self.out, "  {command}")?,
        }
        writeln!(self.out, "      {description}")
    }

    /// An empty line between two groups.
    pub(crate) fn blank(&mut self) -> io::Result<()> {
        writeln!(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(build: impl FnOnce(&mut Ui<'_>) -> io::Result<()>) -> io::Result<String> {
        let mut bytes = Vec::new();
        build(&mut Ui::new(&mut bytes))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    #[test]
    fn an_item_with_empty_arguments_keeps_the_space() -> io::Result<()> {
        let text = written(|ui| ui.help_item("backup", "saves", Some("")))?;
        assert_eq!(text, "  backup \n      saves\n");
        Ok(())
    }

    #[test]
    fn an_item_without_arguments_has_no_space() -> io::Result<()> {
        let text = written(|ui| ui.help_item("sys x", "reads", None))?;
        assert_eq!(text, "  sys x\n      reads\n");
        Ok(())
    }

    #[test]
    fn a_section_starts_with_a_blank_line() -> io::Result<()> {
        let text = written(|ui| ui.help_section("commands:"))?;
        assert_eq!(text, "\ncommands:\n");
        Ok(())
    }
}
