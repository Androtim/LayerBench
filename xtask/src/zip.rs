//! Pure-Rust ZIP archive writer (DEFLATE fixed-Huffman + stored fallback + IEEE CRC-32).

/// Computes standard IEEE 802.3 CRC-32.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Computes FIPS 180-4 SHA-256 hex digest for `SHA256SUMS.txt` without external crates.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut padded = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for blk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().enumerate().take(16) {
            let j = i * 4;
            *slot = u32::from_be_bytes([blk[j], blk[j + 1], blk[j + 2], blk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for w in state {
        for b in w.to_be_bytes() {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

/// Builds a standard ZIP archive containing `(archive_path, bytes)` pairs.
pub fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    struct CdRecord {
        name: String,
        method: u16,
        crc: u32,
        comp_size: u32,
        raw_size: u32,
        local_offset: u32,
    }

    // Fixed deterministic DOS timestamp (2026-01-01 00:00:00)
    const DOS_TIME: u16 = 0;
    const DOS_DATE: u16 = (46 << 9) | (1 << 5) | 1;

    let mut out = Vec::with_capacity(1024 * 512);
    let mut records = Vec::with_capacity(entries.len());

    for (name, raw) in entries {
        let norm_name = name.replace('\\', "/");
        let crc = crc32(raw);
        let deflated = deflate_fixed_lz77(raw);
        let (method, payload): (u16, &[u8]) = if deflated.len() < raw.len() {
            (8, &deflated)
        } else {
            (0, raw)
        };
        let local_offset = out.len() as u32;
        let name_bytes = norm_name.as_bytes();

        // Local file header (30 bytes + name)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&DOS_TIME.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        records.push(CdRecord {
            name: norm_name,
            method,
            crc,
            comp_size: payload.len() as u32,
            raw_size: raw.len() as u32,
            local_offset,
        });
    }

    let cd_offset = out.len() as u32;
    for rec in &records {
        let name_bytes = rec.name.as_bytes();
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&rec.method.to_le_bytes());
        out.extend_from_slice(&DOS_TIME.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.comp_size.to_le_bytes());
        out.extend_from_slice(&rec.raw_size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk start
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&rec.local_offset.to_le_bytes());
        out.extend_from_slice(name_bytes);
    }
    let cd_size = out.len() as u32 - cd_offset;

    // End of Central Directory (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

struct BitWriter {
    bytes: Vec<u8>,
    bit_buf: u32,
    bit_count: u8,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(cap),
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn write_bits_lsb(&mut self, value: u32, bits: u8) {
        self.bit_buf |= (value & ((1u32 << bits) - 1)) << self.bit_count;
        self.bit_count += bits;
        while self.bit_count >= 8 {
            self.bytes.push((self.bit_buf & 0xff) as u8);
            self.bit_buf >>= 8;
            self.bit_count -= 8;
        }
    }

    fn write_huffman_msb(&mut self, code: u32, bits: u8) {
        let reversed = code.reverse_bits() >> (32 - bits);
        self.write_bits_lsb(reversed, bits);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bit_count > 0 {
            self.bytes.push((self.bit_buf & 0xff) as u8);
        }
        self.bytes
    }
}

fn write_fixed_literal(bw: &mut BitWriter, sym: u16) {
    match sym {
        0..=143 => bw.write_huffman_msb(0x30 + sym as u32, 8),
        144..=255 => bw.write_huffman_msb(0x190 + (sym as u32 - 144), 9),
        256..=279 => bw.write_huffman_msb(sym as u32 - 256, 7),
        280..=287 => bw.write_huffman_msb(0xc0 + (sym as u32 - 280), 8),
        _ => unreachable!(),
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn encode_length_distance(bw: &mut BitWriter, length: usize, distance: usize) {
    let mut l_idx = 0usize;
    for i in (0..LEN_BASE.len()).rev() {
        if length >= LEN_BASE[i] as usize {
            l_idx = i;
            break;
        }
    }
    write_fixed_literal(bw, 257 + l_idx as u16);
    if LEN_EXTRA[l_idx] > 0 {
        bw.write_bits_lsb((length - LEN_BASE[l_idx] as usize) as u32, LEN_EXTRA[l_idx]);
    }
    let mut d_idx = 0usize;
    for i in (0..DIST_BASE.len()).rev() {
        if distance >= DIST_BASE[i] as usize {
            d_idx = i;
            break;
        }
    }
    bw.write_huffman_msb(d_idx as u32, 5);
    if DIST_EXTRA[d_idx] > 0 {
        bw.write_bits_lsb(
            (distance - DIST_BASE[d_idx] as usize) as u32,
            DIST_EXTRA[d_idx],
        );
    }
}

pub(crate) fn deflate_fixed_lz77(input: &[u8]) -> Vec<u8> {
    const HASH_SIZE: usize = 1 << 15;
    const HASH_MASK: usize = HASH_SIZE - 1;
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut bw = BitWriter::new(input.len() / 2 + 64);
    bw.write_bits_lsb(1, 1);
    bw.write_bits_lsb(1, 2);

    let hash3 = |pos: usize| -> usize {
        (((input[pos] as usize) << 10) ^ ((input[pos + 1] as usize) << 5) ^ input[pos + 2] as usize)
            & HASH_MASK
    };

    let mut pos = 0usize;
    while pos < input.len() {
        if pos + 3 <= input.len() {
            let h = hash3(pos);
            let prev = head[h];
            head[h] = pos as u32;
            if prev != u32::MAX {
                let prev_pos = prev as usize;
                let dist = pos - prev_pos;
                if (1..=32768).contains(&dist)
                    && input[prev_pos] == input[pos]
                    && input[prev_pos + 1] == input[pos + 1]
                    && input[prev_pos + 2] == input[pos + 2]
                {
                    let max_len = (input.len() - pos).min(258);
                    let mut len = 3usize;
                    while len < max_len && input[prev_pos + len] == input[pos + len] {
                        len += 1;
                    }
                    encode_length_distance(&mut bw, len, dist);
                    let end = (pos + len).min(input.len().saturating_sub(2));
                    let mut k = pos + 1;
                    while k < end {
                        head[hash3(k)] = k as u32;
                        k += 1;
                    }
                    pos += len;
                    continue;
                }
            }
        }
        write_fixed_literal(&mut bw, input[pos] as u16);
        pos += 1;
    }

    write_fixed_literal(&mut bw, 256);
    bw.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_writes_valid_eocd_and_sha256() {
        let zip = build_zip(&[
            ("README.md", b"Hello LayerBench!\nHello LayerBench!\n"),
            ("empty.txt", b""),
        ]);
        assert_eq!(&zip[0..4], &[0x50, 0x4b, 0x03, 0x04]);
        let eocd_off = zip.len() - 22;
        assert_eq!(&zip[eocd_off..eocd_off + 4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
