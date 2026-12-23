//! Chat command parser for the Norn manager layer.
//!
//! Design lifted from the Google AI Mode "MORE" commands.rs
//! copy box relayed 2026-12-21 ("oliver push gpu", "oliver
//! sleep", "oliver heal audio", "oliver export dna").
//! Case-insensitive, optional "oliver"/"norn" prefix, unknown
//! text parses to None -- never guessed. No Clippy commands.

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Sleep,
    PushGpu,
    HealAudio,
    HealVsock,
    ProbeVsock,
    ExportDna,
    ImportDna(String),
    Save,
    Load,
    Reward,
    Punish,
    Status,
    Help,
}

/// Parse one chat line. Returns None for anything unrecognized.
pub fn parse_command(line: &str) -> Option<Command> {
    let lower = line.trim().to_lowercase();
    let mut words: Vec<&str> = lower.split_whitespace().collect();
    // Optional address prefix.
    if matches!(words.first(), Some(&"oliver") | Some(&"norn")) {
        words.remove(0);
    }
    // Drop filler verbs that carry no meaning here.
    words.retain(|w| !matches!(*w, "please" | "the" | "a"));
    match words.as_slice() {
        ["sleep"] | ["go", "sleep"] | ["nap"] => Some(Command::Sleep),
        ["push", "gpu"] | ["gpu"] | ["push", "graphics"] => Some(Command::PushGpu),
        ["heal", "audio"] | ["fix", "audio"] | ["audio"] => Some(Command::HealAudio),
        ["heal", "vsock"] | ["fix", "vsock"] => Some(Command::HealVsock),
        ["probe", "vsock"] | ["vsock"] | ["ping", "guest"] => Some(Command::ProbeVsock),
        ["export", "dna"] | ["dna"] | ["show", "dna"] => Some(Command::ExportDna),
        ["import", "dna", hex] => Some(Command::ImportDna(hex.to_string())),
        ["save"] => Some(Command::Save),
        ["load"] => Some(Command::Load),
        ["good"] | ["good", "norn"] | ["yes"] => Some(Command::Reward),
        ["bad"] | ["bad", "norn"] | ["no"] => Some(Command::Punish),
        ["status"] | ["how", "are", "you"] => Some(Command::Status),
        ["help"] => Some(Command::Help),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_box_commands_parse() {
        assert_eq!(parse_command("oliver push gpu"), Some(Command::PushGpu));
        assert_eq!(parse_command("oliver sleep"), Some(Command::Sleep));
        assert_eq!(parse_command("oliver heal audio"), Some(Command::HealAudio));
        assert_eq!(parse_command("oliver export dna"), Some(Command::ExportDna));
    }

    #[test]
    fn case_prefix_and_variants() {
        assert_eq!(parse_command("  OLIVER   Push GPU "), Some(Command::PushGpu));
        assert_eq!(parse_command("norn probe vsock"), Some(Command::ProbeVsock));
        assert_eq!(parse_command("heal vsock"), Some(Command::HealVsock));
        assert_eq!(parse_command("sleep"), Some(Command::Sleep));
        assert_eq!(parse_command("import dna deadbeef"), Some(Command::ImportDna("deadbeef".into())));
        assert_eq!(parse_command("good norn"), Some(Command::Reward));
        assert_eq!(parse_command("bad"), Some(Command::Punish));
        assert_eq!(parse_command("status"), Some(Command::Status));
    }

    #[test]
    fn unknown_is_none_not_guessed() {
        assert_eq!(parse_command(""), None);
        assert_eq!(parse_command("oliver"), None);
        assert_eq!(parse_command("launch the missiles"), None);
        assert_eq!(parse_command("jealous clippy"), None);
        assert_eq!(parse_command("import dna"), None);
    }
}
