//! Pure-Rust repository hygiene, legal firewall, secret scan, and dependency policy check (`xtask policy`).

use std::fs;
use std::path::{Path, PathBuf};

const MAX_REPO_BLOB_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB

const REQUIRED_GOVERNANCE_FILES: &[&str] = &[
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "CODE_OF_CONDUCT.md",
    "SECURITY.md",
    "CREDITS.md",
    "CONTRIBUTING.md",
    "deny.toml",
    ".github/PULL_REQUEST_TEMPLATE.md",
    ".github/ISSUE_TEMPLATE/config.yml",
    ".github/ISSUE_TEMPLATE/hardware_report.yml",
    ".github/ISSUE_TEMPLATE/edge_case_proposal.yml",
    ".github/ISSUE_TEMPLATE/bug_report.yml",
];

/// Runs all repository policy checks on `root`.
pub fn run_policy_checks(root: &Path) -> Result<PolicySummary, String> {
    let mut violations = Vec::new();

    // 1. Required OSS governance & license files
    for rel in REQUIRED_GOVERNANCE_FILES {
        let p = root.join(rel);
        match fs::metadata(&p) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => {}
            _ => violations.push(format!("Missing or empty governance file: {rel}")),
        }
    }

    // 2. Zero external crates in Cargo.lock
    let lock_path = root.join("Cargo.lock");
    match fs::read_to_string(&lock_path) {
        Ok(text) => validate_cargo_lock(&text, &mut violations),
        Err(e) => violations.push(format!("Failed reading Cargo.lock: {e}")),
    }

    // 3. Walk repo tree for oversized blobs, forbidden strings, and secret tokens
    let mut files_scanned = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries =
            fs::read_dir(&dir).map_err(|e| format!("Failed reading dir {}: {e}", dir.display()))?;
        let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
        children.sort();

        for path in children {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let rel_norm = rel.to_string_lossy().replace('\\', "/");
            if should_skip_rel(&rel_norm) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let meta = fs::metadata(&path)
                .map_err(|e| format!("Failed reading metadata {}: {e}", path.display()))?;
            if meta.len() > MAX_REPO_BLOB_BYTES {
                violations.push(format!(
                    "Blob exceeds 2 MiB limit ({} bytes): {rel_norm}",
                    meta.len()
                ));
            }
            files_scanned += 1;

            if is_text_scannable(&rel_norm)
                && let Ok(bytes) = fs::read(&path)
                && let Ok(text) = std::str::from_utf8(&bytes)
            {
                scan_text_policy(&rel_norm, text, &mut violations);
            }
        }
    }

    if !violations.is_empty() {
        return Err(format!(
            "Policy check failed ({} violation(s)):\n  - {}",
            violations.len(),
            violations.join("\n  - ")
        ));
    }

    Ok(PolicySummary {
        files_scanned,
        governance_files_verified: REQUIRED_GOVERNANCE_FILES.len(),
    })
}

pub struct PolicySummary {
    pub files_scanned: usize,
    pub governance_files_verified: usize,
}

fn should_skip_rel(rel_norm: &str) -> bool {
    let first = rel_norm.split('/').next().unwrap_or("");
    matches!(first, ".git" | "target" | "dist" | "reports")
}

fn is_text_scannable(rel_norm: &str) -> bool {
    let lower = rel_norm.to_ascii_lowercase();
    lower.ends_with(".rs")
        || lower.ends_with(".toml")
        || lower.ends_with(".lock")
        || lower.ends_with(".yml")
        || lower.ends_with(".yaml")
        || lower.ends_with(".md")
        || lower.ends_with(".json")
        || lower.ends_with(".hlsl")
        || lower.ends_with(".txt")
        || lower == ".gitignore"
}

fn validate_cargo_lock(text: &str, violations: &mut Vec<String>) {
    let mut pkg_count = 0usize;
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("name = ") {
            let name = rest.trim_matches('"');
            pkg_count += 1;
            if name != "layerbench" && name != "xtask" {
                violations.push(format!(
                    "Cargo.lock:{}: forbidden external crate '{name}'",
                    idx + 1
                ));
            }
        }
        if trimmed.starts_with("source = ") || trimmed.starts_with("checksum = ") {
            violations.push(format!(
                "Cargo.lock:{}: forbidden external registry/source entry",
                idx + 1
            ));
        }
    }
    if pkg_count < 2 {
        violations.push("Cargo.lock missing expected workspace packages".to_string());
    }
}

fn scan_text_policy(rel_norm: &str, text: &str, violations: &mut Vec<String>) {
    // Patterns are assembled with `concat!` so this source file never embeds literal forbidden strings.
    let forbidden_substrings: &[(&str, &str)] = &[
        (concat!("re", "xs"), "legacy project string"),
        (concat!("mini", "xs"), "legacy project string"),
        (concat!("x", "build"), "legacy build string"),
        (concat!("mini", "vi"), "legacy internal string"),
        (concat!("vi", "rage"), "legacy harness string"),
        (concat!("jl", "vi"), "legacy internal string"),
        (concat!("x", "box"), "commercial console identifier"),
        (concat!("play", "station"), "commercial console identifier"),
        (concat!("nin", "tendo"), "commercial console identifier"),
        (concat!("dur", "ango"), "console codename"),
        (concat!("scar", "lett"), "console codename"),
        (concat!("pros", "pero"), "console codename"),
        (concat!("msi", "xvc"), "console package format"),
        (concat!(".x", "vd"), "console disk format"),
        (concat!(".x", "vc"), "console package format"),
        (concat!("xe", "x2"), "console executable format"),
    ];

    let forbidden_words: &[(&str, &str)] = &[
        (concat!("x", "dk"), "console SDK identifier"),
        (concat!("g", "dk"), "console SDK identifier"),
        (concat!("or", "bis"), "console codename"),
    ];

    let secret_prefixes: &[(&str, &str)] = &[
        (concat!("gh", "p_"), "GitHub personal access token"),
        (concat!("gh", "o_"), "GitHub OAuth token"),
        (concat!("gh", "u_"), "GitHub user token"),
        (concat!("gh", "s_"), "GitHub server token"),
        (concat!("github_", "pat_"), "GitHub fine-grained PAT"),
        (concat!("xox", "b-"), "Slack bot token"),
        (concat!("xox", "p-"), "Slack user token"),
        (concat!("sk-", "live-"), "live API secret key"),
        (concat!("sk-", "proj-"), "project API secret key"),
        (
            concat!("-----BEGIN ", "PRIVATE KEY-----"),
            "private key PEM block",
        ),
        (
            concat!("-----BEGIN RSA ", "PRIVATE KEY-----"),
            "RSA private key PEM block",
        ),
        (
            concat!("-----BEGIN OPENSSH ", "PRIVATE KEY-----"),
            "OpenSSH private key PEM block",
        ),
        (
            concat!("-----BEGIN EC ", "PRIVATE KEY-----"),
            "EC private key PEM block",
        ),
    ];

    for (line_idx, line) in text.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        for &(pat, reason) in forbidden_substrings {
            if lower.contains(pat) {
                violations.push(format!("{rel_norm}:{}: {reason}", line_idx + 1));
            }
        }
        for &(word, reason) in forbidden_words {
            if contains_ascii_word(&lower, word) {
                violations.push(format!("{rel_norm}:{}: {reason}", line_idx + 1));
            }
        }
        for &(prefix, reason) in secret_prefixes {
            if line.contains(prefix) {
                violations.push(format!("{rel_norm}:{}: potential {reason}", line_idx + 1));
            }
        }
        if has_aws_access_key(line) {
            violations.push(format!(
                "{rel_norm}:{}: potential AWS access key ID",
                line_idx + 1
            ));
        }
    }
}

fn contains_ascii_word(haystack: &str, word: &str) -> bool {
    let h = haystack.as_bytes();
    let w = word.as_bytes();
    if w.is_empty() || h.len() < w.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(word) {
        let abs = start + pos;
        let left_ok = abs == 0 || !h[abs - 1].is_ascii_alphanumeric() && h[abs - 1] != b'_';
        let right_idx = abs + w.len();
        let right_ok =
            right_idx == h.len() || (!h[right_idx].is_ascii_alphanumeric() && h[right_idx] != b'_');
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn has_aws_access_key(line: &str) -> bool {
    let prefix = concat!("AK", "IA");
    let bytes = line.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = line[start..].find(prefix) {
        let abs = start + pos;
        if abs + 20 <= bytes.len()
            && bytes[abs + 4..abs + 20]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return true;
        }
        start = abs + 4;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_forbidden_strings_and_secrets() {
        let mut v = Vec::new();
        let sample_legacy = format!("testing {}", concat!("re", "xs"));
        let sample_token = format!("token={}", concat!("gh", "p_1234567890"));
        let sample_aws = format!("key={}1234567890ABCDEF", concat!("AK", "IA"));
        scan_text_policy("sample.rs", &sample_legacy, &mut v);
        scan_text_policy("sample.rs", &sample_token, &mut v);
        scan_text_policy("sample.rs", &sample_aws, &mut v);
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn allows_clean_rust_and_rejects_external_cargo_lock_crates() {
        let mut v = Vec::new();
        scan_text_policy(
            "clean.rs",
            "XInputGetState Direct3D 12 LayerBench procedural scene",
            &mut v,
        );
        assert!(v.is_empty());

        let bad_lock = "[[package]]\nname = \"layerbench\"\n[[package]]\nname = \"serde\"\nsource = \"registry\"";
        validate_cargo_lock(bad_lock, &mut v);
        assert_eq!(v.len(), 2);
    }
}
