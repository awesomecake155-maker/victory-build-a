//! Lower the wave-wide allocation of two transmission tile lists on wave32.
//!
//! Ported from trustno1-coder/VIctory-NVIDIA commit `69e7e009` ("Fix
//! transmission tile allocation on wave32 hosts"), GPL-3.0-or-later.
//!
//! `water_shading:CS_TransmissionVolumetrics_GenerateTiles` (the game,
//! `1aa247ed3653b616`, one console wave of 64 lanes, one lane a tile) appends
//! each tile with water to one of two lists that the water's tiled light
//! (`CS_TransmissionVolumetrics_Tiled` `5dc3b25986622949` and
//! `_Tiled_LocalLights` `6f225b641c5b0708`) then shades. Each append is the
//! 64-lane allocation idiom (`s_bcnt1`/`s_ff1` of EXEC, one
//! `buffer_atomic_add` for the whole wave, `v_readfirstlane` of its result,
//! `v_mbcnt` lo/hi): on two host waves of 32 it holds only if both halves
//! agree on one count, one atomic and one base. Here, on a host of 32-lane
//! waves, each lane reserves its own slot with its own atomic instead, so the
//! lists hold every tile once whatever the host's waves do.
//!
//! `VICTORY_WATER_TILES=0` leaves the program as the console has it. Only
//! this container's shader cache key carries the switch ([`key_applies`],
//! `victory-gpu`'s `shader_cache`): flipping it translates this one again.

use std::ops::Range;

use crate::native::{HwStage, NativeProgram};
use crate::ShaderError;

/// The DXBC digest of the container that holds `_GenerateTiles`.
pub(super) const CONTAINER_ID: [u8; 16] = [
    0xf5, 0xd1, 0x0c, 0xde, 0x74, 0x33, 0x37, 0x82, 0xf3, 0x0f, 0x9b, 0xb5, 0x56, 0xc0, 0x73, 0xd4,
];
/// FNV-1a (64 bits) of its GFX10 code, as stored.
const PROGRAM_ID: u64 = 0x377a_8d97_4fb8_631f;
const PROGRAM_BYTES: usize = 2112;

/// `VICTORY_WATER_TILES`: on unless `0`, read once.
pub fn water_tiles() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| on_from(std::env::var("VICTORY_WATER_TILES").ok().as_deref()))
}

/// [`water_tiles`] from the variable's value: off only for `0`.
fn on_from(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// Whether the program of the container with `digest` gets [`rewrite`]: the
/// switch on, a host of 32-lane waves, and that one container.
pub(super) fn applies(on: bool, host_max_wave: u32, digest: &[u8; 16]) -> bool {
    on && host_max_wave == 32 && *digest == CONTAINER_ID
}

/// Whether the shader cache keys the translation of `container` (a whole DXBC
/// container, its digest at bytes 4..20) on [`water_tiles`]: that one
/// container, on a host of 32-lane waves, whichever way the switch is.
pub fn key_applies(host_max_wave: u32, container: &[u8]) -> bool {
    host_max_wave == 32
        && container.len() >= 20
        && container[..4] == *b"DXBC"
        && container[4..20] == CONTAINER_ID
}

fn fingerprint(code: &[u8]) -> u64 {
    code.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Rewrites `native` in place; an error (and `native` unchanged) when it is
/// not the program this was made for.
pub(super) fn rewrite(native: &mut NativeProgram) -> Result<(), ShaderError> {
    if native.stage != HwStage::Cs || !native.wave64 || native.code.len() != PROGRAM_BYTES {
        return Err(ShaderError::Malformed("unexpected transmission tile program"));
    }
    if fingerprint(&native.code) != PROGRAM_ID {
        return Err(ShaderError::Malformed("unexpected transmission tile program body"));
    }
    rewrite_code(&mut native.code);
    Ok(())
}

/// The two appends of `code` (at least `0x774` bytes), rewritten.
fn rewrite_code(code: &mut [u8]) {
    // The incoming EXEC masks already select the two disjoint classes. Keep
    // those masks and the original counters, but reserve one slot per lane.
    // The original v_mov_b32 source is inline constant 0; its low bit makes
    // it inline constant 1. Keep every address, atomic, and wait from the
    // input program. Its branch targets and index reversal stay in place.
    let mut unit_move: [u8; 4] = code[0x6c4..0x6c8].try_into().unwrap();
    unit_move[0] |= 1;
    let nop: [u8; 4] = code[0x6d8..0x6dc].try_into().unwrap();
    inline_append(code, 0x6a8..0x704, unit_move, nop, &[0x6dc..0x6e4, 0x6f0..0x6f4]);
    inline_append(
        code,
        0x70c..0x774,
        unit_move,
        nop,
        &[0x740..0x748, 0x74c..0x754, 0x75c..0x760, 0x770..0x774],
    );
}

/// `body` becomes `unit_move`, then the `kept` ranges (each inside `body`,
/// in order), then `nop`s to its end.
fn inline_append(
    code: &mut [u8],
    body: Range<usize>,
    unit_move: [u8; 4],
    nop: [u8; 4],
    kept: &[Range<usize>],
) {
    let mut append = Vec::with_capacity(body.len());
    append.extend_from_slice(&unit_move);
    for range in kept {
        append.extend_from_slice(&code[range.clone()]);
    }
    let written = append.len();
    let body = &mut code[body];
    body[..written].copy_from_slice(&append);
    for slot in body[written..].chunks_exact_mut(4) {
        slot.copy_from_slice(&nop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::StageIo;

    /// A code buffer of the program's size whose dword at byte `i` is
    /// `i | 0xA000_0000` (each dword tells where it came from).
    fn marked() -> Vec<u8> {
        (0..PROGRAM_BYTES / 4).flat_map(|d| (d as u32 * 4 | 0xA000_0000).to_le_bytes()).collect()
    }

    fn dword(code: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(code[at..at + 4].try_into().unwrap())
    }

    fn program(code: Vec<u8>) -> NativeProgram {
        NativeProgram {
            stage: HwStage::Cs,
            wave64: true,
            vgprs: 16,
            layout: vec![],
            used: vec![],
            io: StageIo::default(),
            code,
        }
    }

    #[test]
    fn water_tiles_is_on_unless_zero() {
        assert!(on_from(None));
        assert!(on_from(Some("")));
        assert!(on_from(Some("1")));
        assert!(on_from(Some("yes")));
        assert!(!on_from(Some("0")));
        assert!(!on_from(Some(" 0 ")));
    }

    #[test]
    fn only_the_generate_tiles_container_on_wave32_with_the_switch_on() {
        assert!(applies(true, 32, &CONTAINER_ID));
        assert!(!applies(false, 32, &CONTAINER_ID));
        assert!(!applies(true, 64, &CONTAINER_ID));
        assert!(!applies(true, 0, &CONTAINER_ID));
        let mut other = CONTAINER_ID;
        other[15] ^= 1;
        assert!(!applies(true, 32, &other));
    }

    #[test]
    fn each_append_is_one_slot_per_lane_then_nops() {
        let mut code = marked();
        let before = code.clone();
        rewrite_code(&mut code);
        let unit = dword(&before, 0x6c4) | 1;
        let nop = dword(&before, 0x6d8);
        // First append, 0x6a8..0x704: the unit move, 0x6dc..0x6e4, 0x6f0..0x6f4, nops.
        let first = [unit, dword(&before, 0x6dc), dword(&before, 0x6e0), dword(&before, 0x6f0)];
        for (i, want) in first.iter().enumerate() {
            assert_eq!(dword(&code, 0x6a8 + 4 * i), *want, "first append, dword {i}");
        }
        for at in (0x6a8 + 16..0x704).step_by(4) {
            assert_eq!(dword(&code, at), nop, "first append's tail at {at:#x}");
        }
        // Second append, 0x70c..0x774.
        let second = [
            unit,
            dword(&before, 0x740),
            dword(&before, 0x744),
            dword(&before, 0x74c),
            dword(&before, 0x750),
            dword(&before, 0x75c),
            dword(&before, 0x770),
        ];
        for (i, want) in second.iter().enumerate() {
            assert_eq!(dword(&code, 0x70c + 4 * i), *want, "second append, dword {i}");
        }
        for at in (0x70c + 28..0x774).step_by(4) {
            assert_eq!(dword(&code, at), nop, "second append's tail at {at:#x}");
        }
        // Nothing outside the two appends moves (0x704..0x70c is the branch between them).
        assert_eq!(code[..0x6a8], before[..0x6a8]);
        assert_eq!(code[0x704..0x70c], before[0x704..0x70c]);
        assert_eq!(code[0x774..], before[0x774..]);
    }

    #[test]
    fn the_unit_move_sets_only_the_low_bit_of_its_source() {
        // v_mov_b32 v5, 0 (VOP1: src0 0x80, inline 0) becomes v_mov_b32 v5, 1 (0x81).
        let mut code = marked();
        code[0x6c4..0x6c8].copy_from_slice(&0x7E0A_0280_u32.to_le_bytes());
        rewrite_code(&mut code);
        assert_eq!(dword(&code, 0x6a8), 0x7E0A_0281);
        assert_eq!(dword(&code, 0x70c), 0x7E0A_0281);
    }

    #[test]
    fn the_cache_keys_only_that_container_on_wave32() {
        let mut container = b"DXBC".to_vec();
        container.extend_from_slice(&CONTAINER_ID);
        container.extend_from_slice(&[0; 12]);
        assert!(key_applies(32, &container));
        assert!(!key_applies(64, &container));
        assert!(!key_applies(0, &container));
        assert!(!key_applies(32, &container[..19]));
        let mut other = container.clone();
        other[19] ^= 1;
        assert!(!key_applies(32, &other));
        let mut not_dxbc = container.clone();
        not_dxbc[0] = b'X';
        assert!(!key_applies(32, &not_dxbc));
    }

    #[test]
    fn another_program_is_refused_and_left_alone() {
        let code = marked();
        assert_ne!(fingerprint(&code), PROGRAM_ID);
        let mut p = program(code.clone());
        assert!(rewrite(&mut p).is_err());
        assert_eq!(p.code, code);
        let mut short = program(code[..PROGRAM_BYTES - 4].to_vec());
        assert!(rewrite(&mut short).is_err());
        let mut wave32 = program(code.clone());
        wave32.wave64 = false;
        assert!(rewrite(&mut wave32).is_err());
        let mut pixel = program(code.clone());
        pixel.stage = HwStage::Ps;
        assert!(rewrite(&mut pixel).is_err());
        assert_eq!(pixel.code, code);
    }

    #[test]
    fn fingerprint_is_fnv1a_64() {
        assert_eq!(fingerprint(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fingerprint(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
/// Whether the tiles with local lights go to the plain list (`VICTORY_WATER_LOCAL_PLAIN=0`:
/// to their own list, as built).
///
/// `_Tiled_LocalLights` (`6f225b641c5b0708`), which lights those tiles, does not end on a host
/// of 32-lane waves: its lanes loop until the translation's round limit stops the program,
/// so the tiles keep no light at all (capture-4, RTX 4070 SUPER: 35 of 49, the dark block
/// beside a lit boat) and the one dispatch costs 8.5 ms of the card. In the plain list
/// `_Tiled` lights them as any other water tile, without the local lights' share (their
/// glow in the water's volume). Replayed: the block gone from the frame's scene colour, the
/// frame 55.6 -> 45.9 ms on the card.
pub(super) fn local_plain() -> bool {
    std::env::var("VICTORY_WATER_LOCAL_PLAIN").map_or(true, |v| v.trim() != "0")
}

/// The class test at 0x6a0, `v_cmpx_eq_u32 exec, 0, v10` (the lanes whose tile has no local
/// light take the plain list), becomes `v_cmpx_eq_u32 exec, v10, v10`: every lane does. The
/// local list's append then runs for no lane and its count stays 0.
pub(super) fn local_to_plain(native: &mut NativeProgram) -> Result<(), ShaderError> {
    const AT: usize = 0x6a0;
    const WAS: u32 = 0x7DA4_1480;
    const NOW: u32 = 0x7DA4_150A;
    if native.code.len() != PROGRAM_BYTES || u32::from_le_bytes(native.code[AT..AT + 4].try_into().unwrap()) != WAS {
        return Err(ShaderError::Malformed("unexpected transmission tile program class test"));
    }
    native.code[AT..AT + 4].copy_from_slice(&NOW.to_le_bytes());
    Ok(())
}
