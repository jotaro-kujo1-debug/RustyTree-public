//! Per-executable matching, mirroring apphelp.dll's shape: an EXE entry
//! matches by name (or wildcard), then every MATCHING_FILE attribute the
//! database asserts must hold for the real file. Attributes the caller
//! cannot supply fail the match — fail-closed, because applying a shim to
//! the wrong binary is worse than applying none.
//!
//! Also parses `AppCompatFlags\Layers` registry values
//! (`~ RUNASADMIN WINXPSP3 HIGHDPIAWARE`) into the same fix list, since
//! Explorer's Compatibility tab and PCA write per-executable overrides
//! there and Windows merges them with the SDB result.

use crate::fixes::{Fix, FixKind};
use crate::{
    Node, Sdb, TAG_APP, TAG_APP_NAME, TAG_BIN_FILE_VERSION, TAG_BIN_PRODUCT_VERSION,
    TAG_CHECKSUM, TAG_COMMAND_LINE, TAG_COMPANY_NAME, TAG_CRC_CHECKSUM, TAG_EXE,
    TAG_FLAG, TAG_FLAG_REF, TAG_FLAG_TAGID, TAG_FROM_BIN_FILE_VERSION,
    TAG_FROM_BIN_PRODUCT_VERSION, TAG_INTERNAL_NAME, TAG_LAYER, TAG_LAYER_TAGID,
    TAG_LIBRARY, TAG_MATCHING_FILE, TAG_NAME, TAG_ORIGINAL_FILENAME, TAG_PATCH,
    TAG_PATCH_REF, TAG_PE_CHECKSUM, TAG_PRODUCT_NAME, TAG_SHIM, TAG_SHIM_REF,
    TAG_SHIM_TAGID, TAG_SIZE, TAG_UPTO_BIN_FILE_VERSION, TAG_UPTO_BIN_PRODUCT_VERSION,
    TAG_VENDOR, TAG_WILDCARD_NAME,
};

/// Identity of a real executable (and, via `associated`, files beside it
/// that MATCHING_FILE entries may name).
#[derive(Debug, Clone, Default)]
pub struct ExeIdentity {
    pub name: String,
    pub size: Option<u32>,
    pub checksum: Option<u32>,
    pub pe_checksum: Option<u32>,
    pub crc_checksum: Option<u32>,
    pub bin_file_version: Option<u64>,
    pub bin_product_version: Option<u64>,
    pub company_name: Option<String>,
    pub product_name: Option<String>,
    pub original_filename: Option<String>,
    pub internal_name: Option<String>,
    pub associated: Vec<ExeIdentity>,
}

impl ExeIdentity {
    pub fn named(name: impl Into<String>) -> ExeIdentity {
        ExeIdentity {
            name: name.into(),
            ..Default::default()
        }
    }
    fn base_name(&self) -> &str {
        base_name(&self.name)
    }
}

pub fn base_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchResult {
    pub app_name: Option<String>,
    pub vendor: Option<String>,
    pub exe_name: String,
    /// Shim/flag/patch fixes, layer shims expanded, deduplicated in order.
    pub fixes: Vec<Fix>,
    /// Compatibility-mode layers that applied (names as stored).
    pub layers: Vec<String>,
}

/// Library definitions: shim/flag/layer/patch names the database defines.
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub shims: Vec<String>,
    pub flags: Vec<String>,
    pub patches: Vec<String>,
    /// Layer name -> shim names it expands to.
    pub layers: Vec<(String, Vec<String>)>,
}

pub fn library(sdb: &Sdb) -> Library {
    let mut lib = Library::default();
    let Some(db) = sdb.database() else {
        return lib;
    };
    for library in db.find_all(TAG_LIBRARY) {
        for shim in library.find_all(TAG_SHIM) {
            if let Some(n) = sdb.child_string(shim, TAG_NAME) {
                lib.shims.push(n.to_string());
            }
        }
        for flag in library.find_all(TAG_FLAG) {
            if let Some(n) = sdb.child_string(flag, TAG_NAME) {
                lib.flags.push(n.to_string());
            }
        }
        for patch in library.find_all(TAG_PATCH) {
            if let Some(n) = sdb.child_string(patch, TAG_NAME) {
                lib.patches.push(n.to_string());
            }
        }
        for layer in library.find_all(TAG_LAYER) {
            if let Some(n) = sdb.child_string(layer, TAG_NAME) {
                let shims = layer
                    .find_all(TAG_SHIM_REF)
                    .filter_map(|r| sdb.child_string(r, TAG_NAME))
                    .map(|s| s.to_string())
                    .collect();
                lib.layers.push((n.to_string(), shims));
            }
        }
    }
    lib
}

fn glob_match(pattern: &str, text: &str) -> bool {
    // Case-insensitive * / ? glob, iterative with backtracking.
    let p: Vec<char> = pattern.chars().map(|c| c.to_ascii_lowercase()).collect();
    let t: Vec<char> = text.chars().map(|c| c.to_ascii_lowercase()).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn eq_ci(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Every attribute asserted by one MATCHING_FILE node must hold.
/// Missing identity data fails the match (fail-closed).
fn matching_file_holds(sdb: &Sdb, mf: &Node, id: &ExeIdentity) -> bool {
    let dword_ok = |tag: u16, actual: Option<u32>| match mf.find(tag) {
        None => true,
        Some(n) => match (n.as_dword(), actual) {
            (Some(want), Some(got)) => want == got,
            _ => false,
        },
    };
    if !dword_ok(TAG_SIZE, id.size)
        || !dword_ok(TAG_CHECKSUM, id.checksum)
        || !dword_ok(TAG_PE_CHECKSUM, id.pe_checksum)
        || !dword_ok(TAG_CRC_CHECKSUM, id.crc_checksum)
    {
        return false;
    }
    let version_ok = |exact: u16, from: u16, upto: u16, actual: Option<u64>| {
        if let Some(n) = mf.find(exact) {
            match (n.as_qword(), actual) {
                (Some(want), Some(got)) if want == got => {}
                _ => return false,
            }
        }
        if let Some(n) = mf.find(from) {
            match (n.as_qword(), actual) {
                (Some(want), Some(got)) if got >= want => {}
                _ => return false,
            }
        }
        if let Some(n) = mf.find(upto) {
            match (n.as_qword(), actual) {
                (Some(want), Some(got)) if got <= want => {}
                _ => return false,
            }
        }
        true
    };
    if !version_ok(
        TAG_BIN_FILE_VERSION,
        TAG_FROM_BIN_FILE_VERSION,
        TAG_UPTO_BIN_FILE_VERSION,
        id.bin_file_version,
    ) || !version_ok(
        TAG_BIN_PRODUCT_VERSION,
        TAG_FROM_BIN_PRODUCT_VERSION,
        TAG_UPTO_BIN_PRODUCT_VERSION,
        id.bin_product_version,
    ) {
        return false;
    }
    let string_ok = |tag: u16, actual: &Option<String>| match sdb.child_string(mf, tag) {
        None => true,
        Some(want) => match actual {
            Some(got) => eq_ci(want, got),
            None => false,
        },
    };
    string_ok(TAG_COMPANY_NAME, &id.company_name)
        && string_ok(TAG_PRODUCT_NAME, &id.product_name)
        && string_ok(TAG_ORIGINAL_FILENAME, &id.original_filename)
        && string_ok(TAG_INTERNAL_NAME, &id.internal_name)
}

fn exe_matches(sdb: &Sdb, exe: &Node, id: &ExeIdentity) -> bool {
    let name_ok = match sdb.child_string(exe, TAG_NAME) {
        Some(n) => eq_ci(base_name(n), id.base_name()),
        None => match sdb.child_string(exe, TAG_WILDCARD_NAME) {
            Some(p) => glob_match(base_name(p), id.base_name()),
            None => false,
        },
    };
    if !name_ok {
        return false;
    }
    for mf in exe.find_all(TAG_MATCHING_FILE) {
        // A matching file naming another file must be found among the
        // associated files; unnamed or same-named checks the exe itself.
        let target: Option<&ExeIdentity> = match sdb.child_string(mf, TAG_NAME) {
            None => Some(id),
            Some(n) if eq_ci(base_name(n), id.base_name()) => Some(id),
            Some(n) => id
                .associated
                .iter()
                .find(|a| eq_ci(a.base_name(), base_name(n))),
        };
        match target {
            Some(t) if matching_file_holds(sdb, mf, t) => {}
            _ => return false,
        }
    }
    true
}

fn push_fix(fixes: &mut Vec<Fix>, fix: Fix) {
    if !fixes
        .iter()
        .any(|f| f.kind == fix.kind && eq_ci(&f.name, &fix.name))
    {
        fixes.push(fix);
    }
}

/// Resolve a *_TAGID dword reference to the NAME of the node it points at.
fn tagid_name<'a>(sdb: &'a Sdb, exe: &Node, tag: u16) -> Option<&'a str> {
    let offset = exe.find(tag)?.as_dword()? as usize;
    let node = sdb.node_at_offset(offset)?;
    sdb.child_string(node, TAG_NAME)
}

fn collect_fixes(sdb: &Sdb, exe: &Node, lib: &Library) -> (Vec<Fix>, Vec<String>) {
    let mut fixes: Vec<Fix> = Vec::new();
    let mut layers: Vec<String> = Vec::new();

    let apply_layer = |name: &str, fixes: &mut Vec<Fix>, layers: &mut Vec<String>| {
        if !layers.iter().any(|l| eq_ci(l, name)) {
            layers.push(name.to_string());
        }
        push_fix(fixes, Fix::new(name, FixKind::Layer));
        if let Some((_, shims)) = lib.layers.iter().find(|(n, _)| eq_ci(n, name)) {
            for shim in shims.clone() {
                push_fix(fixes, Fix::new(shim, FixKind::Shim));
            }
        }
    };

    for r in exe.find_all(TAG_SHIM_REF) {
        if let Some(n) = sdb.child_string(r, TAG_NAME) {
            let mut fix = Fix::new(n, FixKind::Shim);
            fix.command_line = sdb.child_string(r, TAG_COMMAND_LINE).map(|s| s.to_string());
            push_fix(&mut fixes, fix);
        }
    }
    for r in exe.find_all(TAG_FLAG_REF) {
        if let Some(n) = sdb.child_string(r, TAG_NAME) {
            push_fix(&mut fixes, Fix::new(n, FixKind::Flag));
        }
    }
    for r in exe.find_all(TAG_PATCH_REF) {
        if let Some(n) = sdb.child_string(r, TAG_NAME) {
            push_fix(&mut fixes, Fix::new(n, FixKind::Patch));
        }
    }
    // Layer references appear as TAG_LAYER children in some databases.
    for r in exe.find_all(TAG_LAYER) {
        if let Some(n) = sdb.child_string(r, TAG_NAME) {
            let n = n.to_string();
            apply_layer(&n, &mut fixes, &mut layers);
        }
    }
    // TAGID references into the library.
    if let Some(n) = tagid_name(sdb, exe, TAG_SHIM_TAGID) {
        let n = n.to_string();
        push_fix(&mut fixes, Fix::new(n, FixKind::Shim));
    }
    if let Some(n) = tagid_name(sdb, exe, TAG_FLAG_TAGID) {
        let n = n.to_string();
        push_fix(&mut fixes, Fix::new(n, FixKind::Flag));
    }
    if let Some(n) = tagid_name(sdb, exe, TAG_LAYER_TAGID) {
        let n = n.to_string();
        apply_layer(&n, &mut fixes, &mut layers);
    }
    (fixes, layers)
}

/// All EXE entries in the database that match this identity.
pub fn match_exe(sdb: &Sdb, id: &ExeIdentity) -> Vec<MatchResult> {
    let lib = library(sdb);
    let mut out = Vec::new();
    let Some(db) = sdb.database() else {
        return out;
    };
    for app in db.find_all(TAG_APP) {
        let app_name = sdb
            .child_string(app, TAG_NAME)
            .or_else(|| sdb.child_string(app, TAG_APP_NAME))
            .map(|s| s.to_string());
        let vendor = sdb.child_string(app, TAG_VENDOR).map(|s| s.to_string());
        for exe in app.find_all(TAG_EXE) {
            if exe_matches(sdb, exe, id) {
                let exe_name = sdb
                    .child_string(exe, TAG_NAME)
                    .or_else(|| sdb.child_string(exe, TAG_WILDCARD_NAME))
                    .unwrap_or("")
                    .to_string();
                let (fixes, layers) = collect_fixes(sdb, exe, &lib);
                out.push(MatchResult {
                    app_name: app_name.clone(),
                    vendor: vendor.clone(),
                    exe_name,
                    fixes,
                    layers,
                });
            }
        }
    }
    out
}

/// Parse an `AppCompatFlags\Layers` registry value, e.g.
/// `~ RUNASADMIN WINXPSP3 HIGHDPIAWARE`, into fixes. The leading `~`
/// Explorer writes is skipped; unknown tokens are preserved.
pub fn parse_layers_value(value: &str) -> Vec<Fix> {
    let mut out: Vec<Fix> = Vec::new();
    for token in value.split_whitespace() {
        if token == "~" {
            continue;
        }
        let kind = if crate::fixes::VERSION_LAYERS
            .iter()
            .any(|l| l.eq_ignore_ascii_case(token))
        {
            FixKind::Layer
        } else {
            FixKind::Flag
        };
        push_fix(&mut out, Fix::new(token, kind));
    }
    out
}

/// Merge SDB match fixes with Layers-registry overrides (overrides win on
/// duplicates, order: SDB first, then new override tokens).
pub fn merge_fixes(base: Vec<Fix>, overrides: Vec<Fix>) -> Vec<Fix> {
    let mut out = base;
    for fix in overrides {
        push_fix(&mut out, fix);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixes::ActionTag;

    #[test]
    fn layers_value_parses_and_preserves_unknown() {
        let fixes = parse_layers_value("~ RUNASADMIN WINXPSP3 HIGHDPIAWARE SOMETHINGNEW");
        assert_eq!(fixes.len(), 4);
        assert_eq!(fixes[0].action, ActionTag::Elevate);
        assert_eq!(
            fixes[1].action,
            ActionTag::VersionLie("WINXPSP3".into())
        );
        assert_eq!(fixes[1].kind, FixKind::Layer);
        assert_eq!(fixes[2].action, ActionTag::DpiAware);
        assert_eq!(fixes[3].name, "SOMETHINGNEW");
        assert_eq!(fixes[3].action, ActionTag::Unknown);
    }

    #[test]
    fn glob_wildcards() {
        assert!(glob_match("setup*.exe", "Setup32.EXE"));
        assert!(glob_match("game?.exe", "game1.exe"));
        assert!(!glob_match("game?.exe", "game12.exe"));
        assert!(!glob_match("*.dll", "game.exe"));
    }
}
