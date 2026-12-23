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
}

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
