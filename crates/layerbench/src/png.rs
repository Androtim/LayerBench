//! Pure-Rust PNG encoder using Sub scanline filtering and RFC 1951 DEFLATE (fixed Huffman + LZ77).

use crate::sha256::{adler32, crc32};

/// Encodes an RGBA8 (`width * height * 4` bytes, row-major) buffer as a valid standard PNG byte vector.
pub fn encode_rgba8(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);

    // Filter each scanline with PNG Filter Type 1 (Sub, bpp = 4).
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..height as usize {
        raw.push(1); // Filter Type 1: Sub
        let row = &rgba[y * row_bytes..(y + 1) * row_bytes];
        for x in 0..row_bytes {
            let left = if x >= 4 { row[x - 4] } else { 0 };
            raw.push(row[x].wrapping_sub(left));
        }
    }

    let zlib = zlib_compress(&raw);

    let mut out = Vec::with_capacity(64 + zlib.len());
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type: RGBA
    ihdr[10] = 0; // compression: deflate
    ihdr[11] = 0; // filter: adaptive
    ihdr[12] = 0; // interlace: none
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &zlib);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let deflate = deflate_fixed_lz77(data);
    let mut out = Vec::with_capacity(2 + deflate.len() + 4);
    out.push(0x78); // CMF: DEFLATE, 32K window
    out.push(0x9c); // FLG: default compression, valid FCHECK ((0x78*256 + 0x9c) % 31 == 0)
    out.extend_from_slice(&deflate);
    out.extend_from_slice(&adler32(data).to_be_bytes());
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

    /// Writes a Huffman code MSB-first (DEFLATE stores Huffman codes bit-reversed relative to LSB stream).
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

/// Compresses bytes using a single RFC 1951 final fixed-Huffman block with fast LZ77 matching.
pub fn deflate_fixed_lz77(input: &[u8]) -> Vec<u8> {
    const HASH_SIZE: usize = 1 << 15;
    const HASH_MASK: usize = HASH_SIZE - 1;
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut bw = BitWriter::new(input.len() / 2 + 64);

    // BFINAL=1, BTYPE=01 (fixed Huffman)
    bw.write_bits_lsb(1, 1);
    bw.write_bits_lsb(1, 2);

    let hash3 = |pos: usize| -> usize {
        let a = input[pos] as usize;
        let b = input[pos + 1] as usize;
        let c = input[pos + 2] as usize;
        ((a << 10) ^ (b << 5) ^ c) & HASH_MASK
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
                    // Insert skipped intermediate positions minimally for better match ratio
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

    write_fixed_literal(&mut bw, 256); // End of block
    bw.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_fixed_deflate(data: &[u8]) -> Vec<u8> {
        struct Reader<'a> {
            src: &'a [u8],
            byte_pos: usize,
            bit_buf: u32,
            bit_cnt: u8,
        }
        impl<'a> Reader<'a> {
            fn need(&mut self, n: u8) {
                while self.bit_cnt < n && self.byte_pos < self.src.len() {
                    self.bit_buf |= (self.src[self.byte_pos] as u32) << self.bit_cnt;
                    self.byte_pos += 1;
                    self.bit_cnt += 8;
                }
            }
            fn read_bits(&mut self, n: u8) -> u32 {
                if n == 0 {
                    return 0;
                }
                self.need(n);
                let val = self.bit_buf & ((1u32 << n) - 1);
                self.bit_buf >>= n;
                self.bit_cnt -= n;
                val
            }
            fn read_fixed_sym(&mut self) -> u16 {
                let mut code = 0u32;
                for len in 1..=9 {
                    code = (code << 1) | self.read_bits(1);
                    if len == 7 && code <= 0x17 {
                        return (256 + code) as u16;
                    }
                    if len == 8 && (0x30..=0xbf).contains(&code) {
                        return (code - 0x30) as u16;
                    }
                    if len == 8 && (0xc0..=0xc7).contains(&code) {
                        return (280 + code - 0xc0) as u16;
                    }
                    if len == 9 && (0x190..=0x1ff).contains(&code) {
                        return (144 + code - 0x190) as u16;
                    }
                }
                panic!("invalid fixed huffman symbol");
            }
            fn read_dist_sym(&mut self) -> usize {
                let mut code = 0u32;
                for _ in 0..5 {
                    code = (code << 1) | self.read_bits(1);
                }
                code as usize
            }
        }

        let mut r = Reader {
            src: data,
            byte_pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        };
        let bfinal = r.read_bits(1);
        let btype = r.read_bits(2);
        assert_eq!(bfinal, 1);
        assert_eq!(btype, 1);
        let mut out = Vec::new();
        loop {
            let sym = r.read_fixed_sym();
            if sym < 256 {
                out.push(sym as u8);
            } else if sym == 256 {
                break;
            } else {
                let l_idx = (sym - 257) as usize;
                let len = LEN_BASE[l_idx] as usize + r.read_bits(LEN_EXTRA[l_idx]) as usize;
                let d_idx = r.read_dist_sym();
                let dist = DIST_BASE[d_idx] as usize + r.read_bits(DIST_EXTRA[d_idx]) as usize;
                for _ in 0..len {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            }
        }
        out
    }

    #[test]
    fn png_roundtrip_deflate_and_chunks() {
        let mut img = vec![0u8; 32 * 24 * 4];
        for y in 0..24u32 {
            for x in 0..32u32 {
                let i = ((y * 32 + x) * 4) as usize;
                img[i] = (x * 8) as u8;
                img[i + 1] = (y * 10) as u8;
                img[i + 2] = 180;
                img[i + 3] = 255;
            }
        }
        let png = encode_rgba8(32, 24, &img);
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        // Extract IDAT payload (starts at 8 + 25 = 33, length at 33..37, type at 37..41)
        let idat_len = u32::from_be_bytes([png[33], png[34], png[35], png[36]]) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let zlib = &png[41..41 + idat_len];
        let decoded = decode_fixed_deflate(&zlib[2..zlib.len() - 4]);
        assert_eq!(decoded.len(), 24 * (1 + 32 * 4));
        let stored_adler = u32::from_be_bytes([
            zlib[zlib.len() - 4],
            zlib[zlib.len() - 3],
            zlib[zlib.len() - 2],
            zlib[zlib.len() - 1],
        ]);
        assert_eq!(stored_adler, adler32(&decoded));
    }
}
