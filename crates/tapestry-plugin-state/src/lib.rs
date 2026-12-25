//! `tapestry-plugin-state`: store a plugin's own state, not the host's wrapping of it.
//!
//! A desktop host can save plugin state inside format framing: a VST2 `.fxp` chunk header, or a plugin
//! framework's wrapper with a magic and a size before the plugin's bytes and private data after them. A web build
//! of the same plugin loads the plugin's bytes directly. [`normalize`] removes the framing so a project stores
//! one portable payload, and desktop and web open the same state.
//!
//! Only framing that declares its own extent is removed: the `.fxp` chunk size, or a `VC2!` wrapper's size. The
//! plugin's bytes are never cut by guessing; a plugin may append data after its main container (Surge XT writes
//! a compressed extension block after `sub3` in some presets), and that data is kept.
//!
//! [`PayloadKind`] says what the payload starts with:
//! - [`PayloadKind::Sub3`]: a complete `sub3` patch container (a 4-byte `sub3` tag, a little-endian XML size,
//!   six little-endian wavetable sizes, then the XML and the wavetables). Written from the container's published
//!   layout; no plugin code is used.
//! - [`PayloadKind::Opaque`]: anything else.
//!
//! A desktop host's saved state comes in its plugin format's container. [`normalize_host_state`] takes it as the
//! host stored it ([`HostContainer`]): a VST3 component chunk is normalized as above; an Audio Unit `ClassInfo`
//! property list (binary, `bplist00`) gives up the plugin's own data under `jucePluginState` (or another key
//! through [`plist_data`]) first.
//!
//! Normalizing never fails and never allocates: it returns a slice of the input.
#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Length of a VST2 `fxChunkSet` header (`CcnK` at 0, `FPCh` at 8, big-endian chunk size at 56).
pub const FXP_CHUNK_HEADER: usize = 60;

/// Length of the `sub3` container header.
pub const SUB3_HEADER: usize = 32;

/// Length of a `VC2!` wrapper header (the magic, then a little-endian payload size).
pub const VC2_HEADER: usize = 8;

/// The framing removed around the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// The input was the payload.
    None,
    /// A VST2 `.fxp` opaque-chunk header.
    FxpChunk,
    /// A plugin framework's wrapper: a preamble of this many bytes, and any private data after the payload.
    Wrapped {
        /// Bytes before the payload.
        preamble: usize,
    },
    /// An Audio Unit `ClassInfo` property list; the payload was its plugin-data entry (itself unwrapped if it was a
    /// `VC2!` wrapper).
    AuPlist,
}

/// How a desktop host stored a plugin's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostContainer {
    /// Bytes as the plugin gave them (a VST3 component chunk, a CLAP state stream, a `.fxp` file).
    Raw,
    /// An Audio Unit `ClassInfo` dictionary as a binary property list (`bplist00`).
    AuPlist,
}

/// The `ClassInfo` key under which JUCE-based Audio Units (Surge XT among them) keep their own state.
pub const JUCE_PLUGIN_STATE_KEY: &str = "jucePluginState";

/// What the payload starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadKind {
    /// A complete `sub3` patch container, possibly followed by more of the plugin's own data.
    Sub3,
    /// Bytes this crate does not read; stored and returned as they are.
    Opaque,
}

/// A plugin's own state found inside saved bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Normalized<'a> {
    /// What was removed around it.
    pub framing: Framing,
    /// What it starts with.
    pub kind: PayloadKind,
    /// The bytes to store.
    pub payload: &'a [u8],
}

fn le32(bytes: &[u8], i: usize) -> usize {
    u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize
}

/// The length of the `sub3` container starting at `bytes[0]`, if a complete one starts there.
pub fn sub3_len(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < SUB3_HEADER || &bytes[0..4] != b"sub3" {
        return None;
    }
    let mut total = SUB3_HEADER;
    for i in (4..SUB3_HEADER).step_by(4) {
        total = total.checked_add(le32(bytes, i))?;
    }
    (le32(bytes, 4) > 0 && total <= bytes.len()).then_some(total)
}

/// The VST2 `.fxp` chunk inside `bytes`, if `bytes` is a chunk preset. A size past the end is cut to the file.
pub fn fxp_chunk(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() < FXP_CHUNK_HEADER || &bytes[0..4] != b"CcnK" || &bytes[8..12] != b"FPCh" {
        return None;
    }
    let size = u32::from_be_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]) as usize;
    let body = &bytes[FXP_CHUNK_HEADER..];
    Some(&body[..size.min(body.len())])
}

/// The payload of a `VC2!` wrapper, if `bytes` is one whose declared size fits.
pub fn vc2_payload(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() < VC2_HEADER || &bytes[0..4] != b"VC2!" {
        return None;
    }
    let size = le32(bytes, 4);
    bytes.get(VC2_HEADER..VC2_HEADER.checked_add(size)?)
}

/// The plugin's own state inside `bytes`: a `.fxp` chunk header or a `VC2!` wrapper is removed (to its
/// declared size); anything else is returned whole.
pub fn normalize(bytes: &[u8]) -> Normalized<'_> {
    let (framing, payload) = if let Some(chunk) = fxp_chunk(bytes) {
        (Framing::FxpChunk, chunk)
    } else if let Some(inner) = vc2_payload(bytes) {
        (
            Framing::Wrapped {
                preamble: VC2_HEADER,
            },
            inner,
        )
    } else {
        (Framing::None, bytes)
    };
    let kind = if sub3_len(payload).is_some() {
        PayloadKind::Sub3
    } else {
        PayloadKind::Opaque
    };
    Normalized {
        framing,
        kind,
        payload,
    }
}

/// The plugin's own state inside a desktop host's saved bytes. For [`HostContainer::AuPlist`], the
/// `jucePluginState` data is taken out of the property list and normalized; a property list without it (or not a
/// binary one) is returned whole and [`PayloadKind::Opaque`], so nothing is lost.
pub fn normalize_host_state(container: HostContainer, bytes: &[u8]) -> Normalized<'_> {
    match container {
        HostContainer::Raw => normalize(bytes),
        HostContainer::AuPlist => match plist_data(bytes, JUCE_PLUGIN_STATE_KEY) {
            Some(inner) => {
                let n = normalize(inner);
                Normalized {
                    framing: Framing::AuPlist,
                    ..n
                }
            }
            None => Normalized {
                framing: Framing::None,
                kind: PayloadKind::Opaque,
                payload: bytes,
            },
        },
    }
}

/// A binary property list (`bplist00`) being read; every read is bounds-checked.
struct Bplist<'a> {
    b: &'a [u8],
    offset_size: usize,
    ref_size: usize,
    objects: usize,
    table: usize,
}

fn be_uint(bytes: &[u8], at: usize, size: usize) -> Option<usize> {
    if size == 0 || size > 8 {
        return None;
    }
    let field = bytes.get(at..at.checked_add(size)?)?;
    let v = field.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
    usize::try_from(v).ok()
}

impl<'a> Bplist<'a> {
    fn parse(b: &'a [u8]) -> Option<(Self, usize)> {
        if b.len() < 8 + 32 || &b[0..8] != b"bplist00" {
            return None;
        }
        let t = b.len() - 32;
        let p = Bplist {
            b,
            offset_size: usize::from(b[t + 6]),
            ref_size: usize::from(b[t + 7]),
            objects: be_uint(b, t + 8, 8)?,
            table: be_uint(b, t + 24, 8)?,
        };
        let top = be_uint(b, t + 16, 8)?;
        Some((p, top))
    }

    fn offset(&self, obj: usize) -> Option<usize> {
        if obj >= self.objects {
            return None;
        }
        let at = self.table.checked_add(obj.checked_mul(self.offset_size)?)?;
        be_uint(self.b, at, self.offset_size)
    }

    /// The object's marker and, for sized types, its count and where its contents start.
    fn header(&self, obj: usize) -> Option<(u8, usize, usize)> {
        let at = self.offset(obj)?;
        let marker = *self.b.get(at)?;
        let info = usize::from(marker & 0x0f);
        if info != 0x0f {
            return Some((marker >> 4, info, at + 1));
        }
        // The count follows as an integer object: 0x1n, then 2^n big-endian bytes.
        let int = *self.b.get(at + 1)?;
        if int >> 4 != 0x1 {
            return None;
        }
        let size = 1usize << (int & 0x0f);
        Some((marker >> 4, be_uint(self.b, at + 2, size)?, at + 2 + size))
    }

    fn bytes_of(&self, obj: usize, kind: u8) -> Option<&'a [u8]> {
        let (k, len, start) = self.header(obj)?;
        if k != kind {
            return None;
        }
        self.b.get(start..start.checked_add(len)?)
    }

    fn obj_ref(&self, at: usize) -> Option<usize> {
        be_uint(self.b, at, self.ref_size)
    }
}

/// The data stored under `key` in the top-level dictionary of a binary property list, if it has one.
pub fn plist_data<'a>(plist: &'a [u8], key: &str) -> Option<&'a [u8]> {
    const DATA: u8 = 0x4;
    const ASCII: u8 = 0x5;
    const DICT: u8 = 0xd;
    let (p, top) = Bplist::parse(plist)?;
    let (kind, count, start) = p.header(top)?;
    if kind != DICT {
        return None;
    }
    let values = start.checked_add(count.checked_mul(p.ref_size)?)?;
    for i in 0..count {
        let k = p.obj_ref(start + i * p.ref_size)?;
        if p.bytes_of(k, ASCII) == Some(key.as_bytes()) {
            return p.bytes_of(p.obj_ref(values + i * p.ref_size)?, DATA);
        }
    }
    None
}

/// The README's example is a test.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

#[cfg(test)]
mod tests {
    extern crate alloc;
    extern crate std;
    use super::*;
    use alloc::vec::Vec;

    /// A `sub3` container with `xml` and wavetables of the given lengths.
    fn sub3(xml: &[u8], wavetables: [usize; 6]) -> Vec<u8> {
        let mut v = Vec::from(*b"sub3");
        v.extend((xml.len() as u32).to_le_bytes());
        for w in wavetables {
            v.extend((w as u32).to_le_bytes());
        }
        v.extend(xml);
        for (i, w) in wavetables.into_iter().enumerate() {
            v.extend(core::iter::repeat_n(i as u8 + 1, w));
        }
        v
    }

    fn fxp(chunk: &[u8]) -> Vec<u8> {
        let mut v = Vec::from(*b"CcnK\0\0\0\0FPCh");
        v.resize(56, 0);
        v.extend((chunk.len() as u32).to_be_bytes());
        v.extend(chunk);
        v
    }

    fn vc2(payload: &[u8], private: &[u8]) -> Vec<u8> {
        let mut v = Vec::from(*b"VC2!");
        v.extend((payload.len() as u32).to_le_bytes());
        v.extend(payload);
        v.extend(private);
        v
    }

    #[test]
    fn a_bare_container_is_kept_as_it_is() {
        let s = sub3(b"<patch/>", [0, 3, 0, 0, 5, 0]);
        let n = normalize(&s);
        assert_eq!(
            n,
            Normalized {
                framing: Framing::None,
                kind: PayloadKind::Sub3,
                payload: &s
            }
        );
        assert_eq!(sub3_len(&s), Some(32 + 8 + 8));
    }

    #[test]
    fn an_fxp_preset_and_a_wrapped_state_give_the_same_payload() {
        let s = sub3(b"<patch revision='1'/>", [4, 0, 0, 0, 0, 0]);
        let framed = fxp(&s);
        let from_fxp = normalize(&framed);
        assert_eq!(
            (from_fxp.framing, from_fxp.kind, from_fxp.payload),
            (Framing::FxpChunk, PayloadKind::Sub3, &s[..])
        );
        let wrapped = vc2(&s, b"<?xml?><JUCEPrivateData/>");
        let from_wrap = normalize(&wrapped);
        assert_eq!(
            from_wrap.framing,
            Framing::Wrapped {
                preamble: VC2_HEADER
            }
        );
        assert_eq!(from_wrap.payload, from_fxp.payload);
        assert_eq!(from_wrap.kind, PayloadKind::Sub3);
    }

    #[test]
    fn plugin_data_after_the_container_is_kept() {
        let mut s = sub3(b"<p/>", [0; 6]);
        s.extend(b"\x28\xb5\x2f\xfd extension");
        assert_eq!(
            normalize(&s),
            Normalized {
                framing: Framing::None,
                kind: PayloadKind::Sub3,
                payload: &s
            }
        );
        let framed = fxp(&s);
        assert_eq!(normalize(&framed).payload, &s[..]);
        let wrapped = vc2(&s, b"private");
        assert_eq!(normalize(&wrapped).payload, &s[..]);
    }

    #[test]
    fn other_state_is_opaque_and_whole() {
        let other = b"{\"gain\":0.5}";
        assert_eq!(
            normalize(other),
            Normalized {
                framing: Framing::None,
                kind: PayloadKind::Opaque,
                payload: other
            }
        );
        let framed = fxp(other);
        let n = normalize(&framed);
        assert_eq!(
            (n.framing, n.kind, n.payload),
            (Framing::FxpChunk, PayloadKind::Opaque, &other[..])
        );
    }

    #[test]
    fn a_wrapper_or_chunk_whose_size_lies_is_handled_without_loss() {
        // A VC2! size past the end is not a wrapper: the bytes are kept whole.
        let mut lying = Vec::from(*b"VC2!");
        lying.extend(1000u32.to_le_bytes());
        lying.extend(b"short");
        assert_eq!(normalize(&lying).framing, Framing::None);
        assert_eq!(normalize(&lying).payload, &lying[..]);
        // A .fxp chunk size past the end is cut to the file.
        let mut f = fxp(b"abc");
        f[56..60].copy_from_slice(&1000u32.to_be_bytes());
        assert_eq!(normalize(&f).payload, b"abc");
        // Too short to be either.
        assert_eq!(normalize(b"CcnK").framing, Framing::None);
        assert_eq!(normalize(b"VC2!").framing, Framing::None);
    }

    #[test]
    fn a_truncated_or_lying_container_header_is_not_sub3() {
        let s = sub3(b"<patch/>", [10, 0, 0, 0, 0, 0]);
        assert_eq!(sub3_len(&s[..s.len() - 1]), None);
        assert_eq!(normalize(&s[..s.len() - 1]).kind, PayloadKind::Opaque);
        assert_eq!(sub3_len(&s[..SUB3_HEADER - 1]), None);
        let mut huge = s.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(sub3_len(&huge), None);
        let mut no_xml = s;
        no_xml[4..8].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(sub3_len(&no_xml), None);
    }

    /// A binary property list holding one dictionary of `entries` (a key, then a string or data value).
    fn bplist(entries: &[(&str, Result<&str, &[u8]>)]) -> Vec<u8> {
        fn sized(out: &mut Vec<u8>, kind: u8, len: usize) {
            if len < 15 {
                out.push(kind << 4 | len as u8);
            } else {
                out.push(kind << 4 | 0x0f);
                out.push(0x12); // a 4-byte integer
                out.extend((len as u32).to_be_bytes());
            }
        }
        let mut out = Vec::from(*b"bplist00");
        let mut offsets = Vec::new();
        let n = entries.len();
        // Object 0: the dictionary; keys are objects 1..=n, values n+1..=2n.
        offsets.push(out.len());
        sized(&mut out, 0xd, n);
        for i in 0..2 * n {
            out.push((i + 1) as u8);
        }
        for (k, _) in entries {
            offsets.push(out.len());
            sized(&mut out, 0x5, k.len());
            out.extend(k.as_bytes());
        }
        for (_, v) in entries {
            offsets.push(out.len());
            match v {
                Ok(s) => {
                    sized(&mut out, 0x5, s.len());
                    out.extend(s.as_bytes());
                }
                Err(d) => {
                    sized(&mut out, 0x4, d.len());
                    out.extend(*d);
                }
            }
        }
        let table = out.len();
        for o in &offsets {
            out.extend((*o as u32).to_be_bytes());
        }
        out.extend([0u8; 6]);
        out.extend([4u8, 1u8]);
        out.extend((offsets.len() as u64).to_be_bytes());
        out.extend(0u64.to_be_bytes());
        out.extend((table as u64).to_be_bytes());
        out
    }

    #[test]
    fn an_audio_unit_class_info_gives_the_same_payload_as_the_preset() {
        let s = sub3(b"<patch revision='1'/>", [0, 0, 20, 0, 0, 0]);
        let wrapped = vc2(&s, b"<JUCEPrivateData/>");
        let plist = bplist(&[
            ("manufacturer", Ok("VmbA")),
            ("name", Ok("Untitled")),
            (JUCE_PLUGIN_STATE_KEY, Err(&wrapped)),
        ]);
        let n = normalize_host_state(HostContainer::AuPlist, &plist);
        assert_eq!(
            n,
            Normalized {
                framing: Framing::AuPlist,
                kind: PayloadKind::Sub3,
                payload: &s
            }
        );
        assert_eq!(
            n.payload,
            normalize(&fxp(&s)).payload,
            "desktop AU state and the .fxp agree"
        );
        assert_eq!(plist_data(&plist, "name"), None, "a string is not data");
        assert_eq!(
            normalize_host_state(HostContainer::Raw, &wrapped).payload,
            &s[..]
        );
    }

    #[test]
    fn a_property_list_without_plugin_data_or_that_is_damaged_is_kept_whole() {
        let plist = bplist(&[("name", Ok("Untitled"))]);
        let n = normalize_host_state(HostContainer::AuPlist, &plist);
        assert_eq!(
            (n.framing, n.kind, n.payload),
            (Framing::None, PayloadKind::Opaque, &plist[..])
        );
        let xml = b"<?xml version=\"1.0\"?><plist><dict/></plist>";
        assert_eq!(
            normalize_host_state(HostContainer::AuPlist, xml).payload,
            &xml[..]
        );
        // Every truncation of a good list either finds nothing or stays in bounds.
        let good = bplist(&[(JUCE_PLUGIN_STATE_KEY, Err(b"0123456789abcdefXYZ"))]);
        assert_eq!(
            plist_data(&good, JUCE_PLUGIN_STATE_KEY),
            Some(&b"0123456789abcdefXYZ"[..])
        );
        for cut in 0..good.len() {
            let _ = plist_data(&good[..cut], JUCE_PLUGIN_STATE_KEY);
        }
        // Damaged trailers and offsets.
        for i in 8..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            let _ = normalize_host_state(HostContainer::AuPlist, &bad);
        }
    }

    /// With `TAPESTRY_FXP_DIR` set to a directory of `.fxp` presets: each one's whole chunk is the payload,
    /// and it starts with a complete `sub3` container.
    #[test]
    fn real_presets_keep_their_whole_chunk() {
        let Some(dir) = std::env::var_os("TAPESTRY_FXP_DIR") else {
            return;
        };
        let mut stack = alloc::vec![std::path::PathBuf::from(dir)];
        let (mut checked, mut with_extension) = (0, 0);
        while let Some(p) = stack.pop() {
            for entry in std::fs::read_dir(&p).expect("a readable directory") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "fxp") {
                    let bytes = std::fs::read(&path).expect("a readable file");
                    let n = normalize(&bytes);
                    assert_eq!(n.framing, Framing::FxpChunk, "{}", path.display());
                    assert_eq!(n.kind, PayloadKind::Sub3, "{}", path.display());
                    assert_eq!(Some(n.payload), fxp_chunk(&bytes), "{}", path.display());
                    if sub3_len(n.payload) != Some(n.payload.len()) {
                        with_extension += 1;
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "no .fxp files under TAPESTRY_FXP_DIR");
        std::println!("{checked} presets normalized; {with_extension} carry data after sub3, kept");
    }
}
