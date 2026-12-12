//! UserChoiceLatest hash codec.
//!
//! A Rust port of the MIT-licensed
//! [cssxn/UserChoiceLatestHash](https://github.com/cssxn/UserChoiceLatestHash)
//! tables and algorithm, validated against VLC's published vectors.
//!
//! The input is lowercased, split into tokens by a Huffman-style table walk,
//! packed into 16-bit units, then fed through an MD5-seeded double mix.

use md5::{Digest, Md5};

use super::tables::*;

const REPEAT_SENTINEL: u64 = 0xFBFF_FFFF_FFFF_FFFF;
const REPEAT_TOKEN_A: u64 = 0xFE00_0000_0000_0000;
const REPEAT_TOKEN_B: u64 = 0xFE00_8000_0000_0000;
const REPEAT_TOKEN_C: u64 = 0xFF00_0000_0000_0000;
const REPEAT_TOKEN_D: u64 = 0xFE00_7DFF_FFFF_FFFF;
const REPEAT_TOKEN_E: u64 = 0xFE00_801F_7FFF_FFFF;
const SEEN_MODULO: u32 = 0x2803;
const SEEN_QWORDS: usize = 161;

const SEED_A: [u8; 16] = [
    0x00, 0x00, 0xFB, 0x69, 0x95, 0xA3, 0xF8, 0x79, 0x25, 0xEC, 0xE8, 0x3C, 0x05, 0x96, 0xFA, 0x10,
];
const SEED_B: [u8; 16] = [
    0x6D, 0xB9, 0xCE, 0x12, 0x00, 0x00, 0x89, 0x2B, 0x00, 0x00, 0x9F, 0x5B, 0x01, 0x69, 0x7C, 0x2C,
];

#[inline]
fn low_mul(a: u32, b: u32) -> u32 {
    (a as u64).wrapping_mul(b as u64) as u32
}

#[inline]
fn class_from_word(ch: u16) -> u8 {
    let hi = (ch >> 8) as u8;
    if hi != 0 {
        BYTE_CLASS_TABLE[hi as usize].wrapping_add(8)
    } else {
        BYTE_CLASS_TABLE[(ch & 0xFF) as usize]
    }
}

struct EncoderState {
    entries: Vec<u64>,
    seen: [u64; SEEN_QWORDS],
    count: u64,
    last: u64,
    repeat: u32,
    total_units: u32,
}

impl EncoderState {
    fn new() -> Self {
        let mut entries = vec![0u64; 4096];
        entries[0] = 0;
        Self {
            entries,
            seen: [0u64; SEEN_QWORDS],
            count: 1,
            last: REPEAT_SENTINEL,
            repeat: 0,
            total_units: 0,
        }
    }

    fn test_seen(&self, value: u64) -> bool {
        let idx = (value % SEEN_MODULO as u64) as u32;
        self.seen[(idx >> 6) as usize] & (1u64 << (idx & 63)) != 0
    }

    fn mark_seen(&mut self, value: u64) {
        let idx = (value % SEEN_MODULO as u64) as u32;
        self.seen[(idx >> 6) as usize] |= 1u64 << (idx & 63);
    }

    fn push(&mut self, value: u64) {
        if self.count as usize >= self.entries.len() {
            self.entries.resize(self.entries.len() + 1024, 0);
        }
        self.entries[self.count as usize] = value;
        self.count += 1;
    }

    fn find_previous(&self, value: u64) -> Option<u64> {
        if !self.test_seen(value) || self.count == 0 {
            return None;
        }
        let start = self.count.saturating_sub(0x400);
        let mut idx = self.count - 1;
        loop {
            if self.entries[idx as usize] == value {
                return Some(self.count - idx);
            }
            if idx == start {
                return None;
            }
            idx -= 1;
        }
    }
}

/// Build a token from the cursor. Returns (token, kind, len).
fn build_token(cursor: &[u16], pos: usize) -> Option<(u64, u8, u8)> {
    let mut code = TOKEN_REGION[class_from_word(cursor[pos]) as usize + 256] as u32;
    let mut token_len = TOKEN_REGION[code as usize] as u32;
    if pos + token_len as usize > cursor.len() {
        return None;
    }

    let mut table_base = 168u32.wrapping_mul(code);
    loop {
        if token_len == 0 {
            break;
        }
        let mut probe = pos;
        let mut p = 0u32;
        while (cursor[probe] as u64) < (1u64 << TOKEN_BIT_WIDTH[(table_base + p) as usize]) {
            p += 1;
            probe += 1;
            if p >= token_len {
                return Some(finish(cursor, pos, code, token_len, table_base));
            }
        }
        code += 1;
        table_base = 168u32.wrapping_mul(code);
        token_len = TOKEN_REGION[code as usize] as u32;
        if pos + token_len as usize > cursor.len() {
            break;
        }
    }
    Some(finish(cursor, pos, code, token_len, table_base))
}

fn build_token_second(cursor: &[u16], pos: usize) -> Option<(u64, u8, u8)> {
    let remain = (cursor.len() - pos) as u32;
    let mut code = TOKEN_REGION[class_from_word(cursor[pos]) as usize + 256] as u32;
    let mut token_len = TOKEN_REGION[code as usize] as u32;
    if token_len > remain {
        code = FALLBACK_TOKEN_CODE[remain as usize] as u32;
        token_len = TOKEN_REGION[code as usize] as u32;
    }

    let mut table_base = 168u32.wrapping_mul(code);
    'retry: loop {
        if token_len != 0 {
            let mut p = 0u32;
            let mut probe = pos;
            while probe < cursor.len() {
                if (cursor[probe] as u64) >= (1u64 << TOKEN_BIT_WIDTH[(table_base + p) as usize]) {
                    code += 1;
                    table_base = 168u32.wrapping_mul(code);
                    token_len = TOKEN_REGION[code as usize] as u32;
                    if token_len <= remain {
                        continue 'retry;
                    }
                    break;
                }
                p += 1;
                probe += 1;
                if p >= token_len {
                    break;
                }
            }
        }
        break;
    }
    Some(finish_second(cursor, pos, code, token_len, table_base))
}

fn finish(cursor: &[u16], pos: usize, code: u32, token_len: u32, table_base: u32) -> (u64, u8, u8) {
    let mut token = (code as u8 as u64) << 56;
    let mut shift = 56i32;
    for i in 0..token_len {
        shift -= TOKEN_BIT_WIDTH[(table_base + i) as usize] as i32;
        token |= (cursor[pos + i as usize] as u64) << shift;
    }
    (token, code as u8, token_len as u8)
}

fn finish_second(
    cursor: &[u16],
    pos: usize,
    code: u32,
    token_len: u32,
    table_base: u32,
) -> (u64, u8, u8) {
    let mut token = (code as u8 as u64) << 56;
    let mut shift = 56i32;
    for i in 0..token_len {
        if pos + i as usize >= cursor.len() {
            break;
        }
        shift -= TOKEN_BIT_WIDTH[(table_base + i) as usize] as i32;
        token |= (cursor[pos + i as usize] as u64) << shift;
    }
    (token, code as u8, token_len as u8)
}

fn emit_first(st: &mut EncoderState, cursor: &mut usize, token: u64, kind: u8) {
    if token == st.last && st.repeat < 0xFF {
        st.repeat += 1;
        return;
    }

    if st.repeat != 0 {
        if let Some(distance) = st.find_previous(st.last) {
            let rep = st.repeat - 1;
            let entry = if distance >= 0x800 {
                let packed = (token >> 17) | ((rep as u64) << 48) | REPEAT_TOKEN_A;
                st.mark_seen(packed);
                st.push(packed);
                st.last
            } else {
                (token >> 27)
                    | (((distance as u16).wrapping_sub(1) & 0x03FF) as u64 | ((rep as u64) << 11)) << 37
                    | REPEAT_TOKEN_B
            };
            st.mark_seen(entry);
            st.push(entry);
            st.last = REPEAT_SENTINEL;
            st.repeat = 0;
            let back = if distance >= 0x800 {
                LONG_REWIND[kind as usize]
            } else {
                SHORT_REWIND[kind as usize]
            };
            *cursor = cursor.saturating_sub(back as usize);
            return;
        }
    } else if let Some(distance) = st.find_previous(token) {
        if *cursor < usize::MAX {
            let next_kind = TOKEN_REGION[class_from_word(0) as usize + 256];
            let entry = if distance >= 0x800 {
                token
            } else {
                (token >> 18) | ((distance - 1) << 46) | REPEAT_TOKEN_C
            };
            st.mark_seen(entry);
            st.push(entry);
            if distance < 0x800 {
                let idx = SHORT_REWIND[next_kind as usize + 256] as usize;
                *cursor = cursor.saturating_sub(idx);
            }
            st.last = token;
            return;
        }
    }

    st.mark_seen(token);
    st.push(token);
    st.last = token;
}

fn emit_second(st: &mut EncoderState, cursor: &mut usize, token: u64, kind: u8) {
    if token == st.last && st.repeat < 0xFF {
        st.repeat += 1;
        return;
    }

    if st.repeat != 0 {
        if let Some(distance) = st.find_previous(st.last) {
            let rep = st.repeat - 1;
            let entry = if distance >= 0x800 {
                let packed = (token >> 17) | ((rep as u64) << 48) | REPEAT_TOKEN_A;
                st.mark_seen(packed);
                st.push(packed);
                st.last
            } else {
                (token >> 27)
                    | (((distance as u16).wrapping_sub(1) & 0x03FF) as u64 | ((rep as u64) << 11)) << 37
                    | REPEAT_TOKEN_B
            };
            st.mark_seen(entry);
            st.push(entry);
            st.last = REPEAT_SENTINEL;
            st.repeat = 0;
            let back = if distance >= 0x800 {
                LONG_REWIND[kind as usize]
            } else {
                SHORT_REWIND[kind as usize]
            };
            *cursor = cursor.saturating_sub(back as usize);
            return;
        }
    }

    st.mark_seen(token);
    st.push(token);
    st.last = token;
}

fn flush_second(st: &mut EncoderState) {
    if st.repeat == 0 {
        return;
    }
    let entry = if st.last == REPEAT_SENTINEL {
        ((st.repeat as u64) << 48) | REPEAT_TOKEN_D
    } else if let Some(distance) = st.find_previous(st.last) {
        if distance != 0 {
            (((((distance as u16).wrapping_sub(1)) & 0x03FF) as u64) | (((st.repeat - 1) as u64) << 11))
                << 37
                | REPEAT_TOKEN_E
        } else {
            let rt = ((st.repeat as u64) << 48) | REPEAT_TOKEN_D;
            st.mark_seen(rt);
            st.push(rt);
            st.last
        }
    } else {
        let rt = ((st.repeat as u64) << 48) | REPEAT_TOKEN_D;
        st.mark_seen(rt);
        st.push(rt);
        st.last
    };
    st.mark_seen(entry);
    st.push(entry);
    st.repeat = 0;
    st.last = REPEAT_SENTINEL;
}

fn first_pass(st: &mut EncoderState, input: &[u16]) -> usize {
    // Mirrors the C exactly: the initial step is size_t arithmetic, but every
    // recomputation is done in u32, and `quota` is read back as u32.
    let char_count = input.len();
    let mut cursor = 0usize;
    let mut result = (2249744775u64.wrapping_mul(char_count as u32 as u64)) >> 32;
    let mut quota = (result + (((char_count as u64) - result) >> 1)) >> 7;

    while quota as u32 > 1 {
        let limit = quota as u32 - 1;
        let mut processed = 0u32;
        while processed < limit {
            let Some((token, kind, len)) = build_token(input, cursor) else {
                break;
            };
            cursor += len as usize;
            emit_first(st, &mut cursor, token, kind);
            processed += 1;
        }
        let remaining = (input.len() - cursor) as u32;
        result = (2249744775u64.wrapping_mul(remaining as u64)) >> 32;
        // u32 arithmetic, exactly as the C does it.
        let r32 = result as u32;
        quota = ((r32.wrapping_add((remaining.wrapping_sub(r32)) >> 1)) >> 7) as u64;
    }
    cursor
}

fn second_pass(st: &mut EncoderState, input: &[u16]) {
    let mut cursor = 0usize;
    while cursor < input.len() {
        let Some((token, kind, len)) = build_token_second(input, cursor) else {
            break;
        };
        st.total_units += len as u32;
        cursor += len as usize;
        emit_second(st, &mut cursor, token, kind);
    }
    flush_second(st);
}

fn mix_a(words: &[u32], digest: &[u32; 4], seed: &[u32; 4]) -> Option<[u32; 2]> {
    let md0 = digest[0] | 1;
    let md1 = (digest[1] | 1).wrapping_add(0x13DB_0000);
    let (s0, s1, s2, s3) = (seed[0], seed[1], seed[2], seed[3]);

    let mut sum = 0u32;
    let mut acc = 0u32;
    let mut p = 0usize;
    let mut remaining = words.len();

    let loops = ((remaining as u32).wrapping_sub(2) >> 1) + 1;
    let mut mul = md0.wrapping_add(s0);
    for _ in 0..loops {
        acc = acc.wrapping_add(words[p]);
        remaining -= 2;
        let x = acc;
        let hi = x >> 16;
        p += 2;
        let t = low_mul(x, mul).wrapping_sub(low_mul(hi, s3));
        mul = md0.wrapping_add(s0);
        let s = low_mul(t, s1).wrapping_add(low_mul(t >> 16, 0x689B_6B9F));
        let part1 = low_mul(s, 0xEA97_0001).wrapping_sub(low_mul(s >> 16, 0x3C10_1569));
        let w = words[p - 1].wrapping_add(part1);
        let t2 = low_mul(w, md1).wrapping_sub(low_mul(w >> 16, s2));
        let temp = low_mul(t2, 0x59C3_AF2D).wrapping_sub(low_mul(t2 >> 16, 0x2232_E0F1));
        acc = low_mul(temp >> 16, 0x35BD_1EC9).wrapping_add(low_mul(temp, 0x1EC9_0001));
        sum = sum.wrapping_add(part1).wrapping_add(acc);
    }

    if remaining == 1 {
        acc = acc.wrapping_add(words[p]);
        let t = low_mul(acc, md0.wrapping_add(s0)).wrapping_sub(low_mul(acc >> 16, s3));
        let mut part = low_mul(t, s1).wrapping_sub(low_mul(t >> 16, 0x689B_6B9F));
        part = part.wrapping_add(low_mul(t >> 16, 0x3964_6B9F));
        let t2 = low_mul(part, md1).wrapping_sub(low_mul(part >> 16, s2));
        let temp = low_mul(t2, 0x59C3_AF2D).wrapping_sub(low_mul(t2 >> 16, 0x2232_E0F1));
        let extra = low_mul(t2, 0x2A18_AF2D)
            .wrapping_add(low_mul(t2 >> 16, 0x0294_1F0F))
            .wrapping_add(low_mul(temp >> 16, 0x35BD_1EC9));
        acc = extra;
        sum = sum.wrapping_add(part).wrapping_add(acc);
    }

    Some([acc, sum])
}

fn mix_b(words: &[u32], digest: &[u32; 4], seed: &[u32; 4]) -> Option<[u32; 2]> {
    let (s0, s1, s2, s3) = (seed[0], seed[1], seed[2], seed[3]);
    let md1 = digest[1] | 1;
    let md0 = digest[0] | 1;

    let mut sum = 0u32;
    let mut acc = 0u32;
    let mut p = 0usize;
    let mut remaining = words.len();

    let loops = ((remaining as u32).wrapping_sub(2) >> 1) + 1;
    for _ in 0..loops {
        let x = words[p].wrapping_add(acc);
        remaining -= 2;
        p += 2;

        let t = low_mul(x, md0);
        let a = low_mul(t, 0xB111_0000).wrapping_sub(low_mul(t >> 16, 0x3067_4EEF));
        let b = low_mul(a, s2);
        let mut c = b.wrapping_sub(low_mul(a >> 16, 0x78F7_A461));
        c = low_mul(c >> 16, s0)
            .wrapping_sub(low_mul(a >> 16, 0x164D_0000))
            .wrapping_sub(low_mul(b, 0x4693_0000));
        let d = low_mul(c >> 16, 0x257E_1D83).wrapping_add(low_mul(c, 0x1D83_0000));

        let e = words[p - 1].wrapping_add(d);
        let f = low_mul(e, md1);
        let g = low_mul(f, 0x16F5_0000).wrapping_sub(low_mul(f >> 16, 0x5D8B_E90B));
        let h = low_mul(g >> 16, s3);
        let i = low_mul(g, 0x6901_0000).wrapping_add(h);
        let j = low_mul(i, s1);
        let k = (0u32.wrapping_sub(h).wrapping_sub(low_mul(g, 0x6901_0000))) >> 16;
        let m = low_mul(k, 0x7C93_2B89).wrapping_sub(j);
        let mut n = low_mul(k, 0xF231_0000).wrapping_sub(low_mul(m >> 16, 0x405B_6097));
        n = n.wrapping_add(low_mul(j, 0x6097_0000));

        acc = n;
        sum = sum.wrapping_add(d).wrapping_add(acc);
    }

    if remaining == 1 {
        let x = words[p].wrapping_add(acc);
        let t = low_mul(x, md0);
        let a = low_mul(t, 0xB111_0000).wrapping_sub(low_mul(t >> 16, 0x3067_4EEF));
        let b = low_mul(a, s2);
        let c = low_mul(a >> 16, 0xE9B3_0000)
            .wrapping_sub(low_mul(b, 0x4693_0000))
            .wrapping_add(low_mul(
                b.wrapping_sub(low_mul(a >> 16, 0x78F7_A461)) >> 16,
                s0,
            ));
        let d = low_mul(c >> 16, 0x257E_1D83).wrapping_add(low_mul(c, 0x1D83_0000));

        let e = low_mul(d, md1);
        let f = low_mul(e, 0x16F5_0000).wrapping_sub(low_mul(e >> 16, 0x5D8B_E90B));
        let h = low_mul(f >> 16, s3);
        let i = low_mul(f, 0x6901_0000).wrapping_add(h);
        let j = low_mul(i, s1);
        let k = (0u32.wrapping_sub(h).wrapping_sub(low_mul(f, 0x6901_0000))) >> 16;
        let m = low_mul(k, 0x7C93_2B89).wrapping_sub(j);
        let mut n = low_mul(k, 0xF231_0000).wrapping_sub(low_mul(m >> 16, 0x405B_6097));
        n = n.wrapping_add(low_mul(j, 0x6097_0000));

        acc = n;
        sum = sum.wrapping_add(d).wrapping_add(acc);
    }

    Some([acc, sum])
}

/// Hash a canonical `UserChoiceLatest` input string.
///
/// The input is lowercased first; callers pass the concatenated fields.
pub fn hash(canonical: &str) -> Option<String> {
    hash_debug(canonical).ok()
}

/// Same as [`hash`], but reports where processing stopped.
pub fn hash_debug(canonical: &str) -> Result<String, &'static str> {
    let lowered: Vec<u16> = canonical
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c) as u16)
        .collect();

    let mut st = EncoderState::new();
    let first_done = first_pass(&mut st, &lowered);
    if first_done > lowered.len() {
        return Err("first pass over-consumed");
    }
    second_pass(&mut st, &lowered[first_done..]);
    st.entries[0] = (st.total_units as u64) | (st.count << 32);

    let mut packed: Vec<u16> = Vec::with_capacity(st.entries.len() * 4);
    for idx in 0..st.count {
        let value = st.entries[idx as usize];
        for shift in (0..64).step_by(16) {
            let part = (value >> shift) as u16;
            if part != 0 {
                packed.push(part);
            }
        }
    }
    packed.push(0);

    let mut bytes = Vec::with_capacity(packed.len() * 2);
    for w in &packed {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    let digest_bytes = Md5::digest(&bytes);
    let mut digest = [0u32; 4];
    for i in 0..4 {
        digest[i] = u32::from_le_bytes([
            digest_bytes[i * 4],
            digest_bytes[i * 4 + 1],
            digest_bytes[i * 4 + 2],
            digest_bytes[i * 4 + 3],
        ]);
    }

    // The C tests bit 2 of byte_len: `((byte_len & 4) == 0)`. This is NOT the
    // same as `byte_len % 4 == 0`.
    let byte_len = packed.len() * 2;
    let dword_len = byte_len / 4;
    let mix_count = if byte_len & 4 == 0 {
        dword_len
    } else {
        dword_len - 1
    };

    let mut dwords = vec![0u32; packed.len().div_ceil(2)];
    for (i, dw) in dwords.iter_mut().enumerate() {
        let lo = packed[i * 2] as u32;
        let hi = packed.get(i * 2 + 1).copied().unwrap_or(0) as u32;
        *dw = lo | (hi << 16);
    }

    let mut pa = [0u32; 2];
    let mut pb = [0u32; 2];
    if mix_count >= 2 {
        // NOTE: mix_count may be odd. The C reference does not reject that; its
        // pair loop simply reads one DWORD past the odd tail. We mirror that by
        // padding the slice so the read stays in bounds.
        let mut window: Vec<u32> = dwords[..mix_count.min(dwords.len())].to_vec();
        if window.len() < mix_count {
            window.resize(mix_count, 0);
        }
        pa = mix_a(&window, &digest, &seed_words(&SEED_A))
            .ok_or("mix_a rejected")?;
        pb = mix_b(&window, &digest, &seed_words(&SEED_B))
            .ok_or("mix_b rejected")?;
    }

    let low = pa[0] ^ pb[0];
    let high = pa[1] ^ pb[1];
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&low.to_le_bytes());
    out[4..].copy_from_slice(&high.to_le_bytes());
    Ok(base64(&out))
}


fn seed_words(bytes: &[u8; 16]) -> [u32; 4] {
    let mut out = [0u32; 4];
    for i in 0..4 {
        out[i] = u32::from_le_bytes([bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2], bytes[i * 4 + 3]]);
    }
    out
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}
