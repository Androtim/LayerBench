//! Pure-Rust deterministic USTAR `.tar.gz` archive builder (RFC 1952 + POSIX USTAR).

use crate::zip::{crc32, deflate_fixed_lz77};

/// Builds a deterministic `.tar.gz` archive from `(archive_path, mode, bytes)` entries.
pub fn build_tar_gz(entries: &[(&str, u32, &[u8])]) -> Result<Vec<u8>, String> {
    let tar_bytes = build_tar(entries)?;
    let deflated = deflate_fixed_lz77(&tar_bytes);
    let crc = crc32(&tar_bytes);
    let isize_le = (tar_bytes.len() as u32).to_le_bytes();

    let mut gz = Vec::with_capacity(10 + deflated.len() + 8);
    // RFC 1952 GZIP header: ID1, ID2, CM=8 (DEFLATE), FLG=0, MTIME=0, XFL=0, OS=3 (Unix)
    gz.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03]);
    gz.extend_from_slice(&deflated);
    gz.extend_from_slice(&crc.to_le_bytes());
    gz.extend_from_slice(&isize_le);
    Ok(gz)
}

fn build_tar(entries: &[(&str, u32, &[u8])]) -> Result<Vec<u8>, String> {
    // Fixed deterministic timestamp (2026-01-01 00:00:00 UTC)
    const MTIME: u64 = 1_767_225_600;

    let mut tar = Vec::with_capacity(1024 * 512);
    for &(raw_name, mode, payload) in entries {
        let norm_name = raw_name.replace('\\', "/");
        if norm_name.is_empty() || norm_name.len() > 100 {
            return Err(format!("Unsupported USTAR path length: '{norm_name}'"));
        }

        let mut hdr = [0u8; 512];
        hdr[0..norm_name.len()].copy_from_slice(norm_name.as_bytes());
        write_octal(&mut hdr[100..108], mode as u64, 7);
        write_octal(&mut hdr[108..116], 0, 7);
        write_octal(&mut hdr[116..124], 0, 7);
        write_octal(&mut hdr[124..136], payload.len() as u64, 11);
        write_octal(&mut hdr[136..148], MTIME, 11);
        hdr[148..156].fill(b' ');
        hdr[156] = b'0'; // regular file
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        hdr[265..275].copy_from_slice(b"layerbench");
        hdr[297..307].copy_from_slice(b"layerbench");

        let sum: u32 = hdr.iter().map(|&b| b as u32).sum();
        let chk_str = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(chk_str.as_bytes());

        tar.extend_from_slice(&hdr);
        tar.extend_from_slice(payload);
        let rem = payload.len() % 512;
        if rem != 0 {
            tar.resize(tar.len() + (512 - rem), 0);
        }
    }

    // Standard two 512-byte zero blocks at end of archive
    tar.resize(tar.len() + 1024, 0);
    Ok(tar)
}

fn write_octal(dst: &mut [u8], value: u64, digits: usize) {
    let s = format!("{value:0digits$o}\0");
    let n = s.len().min(dst.len());
    dst[..n].copy_from_slice(&s.as_bytes()[..n]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tar_gz_writes_valid_gzip_and_ustar_headers() {
        let tar = build_tar(&[
            ("LayerBench", 0o755, b"ELF_STUB"),
            ("assets/data.txt", 0o644, b"hello"),
        ])
        .unwrap();
        assert_eq!(tar.len() % 512, 0);
        assert_eq!(&tar[257..263], b"ustar\0");
        assert_eq!(&tar[100..108], b"0000755\0");

        let gz = build_tar_gz(&[("README.md", 0o644, b"LayerBench v0.2.0\n")]).unwrap();
        assert_eq!(&gz[0..4], &[0x1f, 0x8b, 0x08, 0x00]);
        let isize_tail = u32::from_le_bytes(gz[gz.len() - 4..].try_into().unwrap());
        assert_eq!(isize_tail, 2048); // 512 header + 512 padded data + 1024 EOF
    }
}
