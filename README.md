## Build A (awesomecake155-maker)

This is "Build A": a build based on VI-BR-PORT (the 8 GB variant of the VIctory
Xbox Series X|S compatibility layer), licensed under GPL-3.0 (see `LICENSE`).
Based on VI-BR-PORT: https://github.com/edsuuu/VI-BR-PORT (itself a VIctory fork)
Original VIctory: https://github.com/Marvisak/VIctory (credits in docs/README-fxceless.md).

### Status

- Chapter 1 is reached, at about 5–6 FPS on the boat (user report).
- Frame generation is unsupported.

### Launcher setup

Build A runs through the XSEmu launcher as a custom runner:

- Repository: https://github.com/awesomecake155-maker/victory-build-a.git
- Pinned commit: set by the runner (`runner.json` in the runner folder). The
  runner currently records `b5b31e9`.
- The launcher passes no environment variables and no command-line flags, so
  Build A's run settings are built in (see below).
- Precaching: unsupported.

### Requirements and known issues

- Requires Windows and a Direct3D 12 GPU.
- Tested only on 16 GB RAM with an RTX 4050 Laptop GPU (6 GB VRAM). On 16 GB,
  RAM runs close to exhaustion.
- Water banding and black 16×16 blocks around boats. The fix for these was not
  ported.
- Frame generation is unsupported.

### Built-in defaults

Build A sets the run settings from run `20261128-043044-138-a-39572` as defaults
(`BUILD_A_DEFAULTS` in `apps/victory/src/main.rs`, applied by
`apply_build_a_defaults()`). Each default is applied only if that variable is
unset, so setting the variable yourself overrides it. The list includes
`VICTORY_LOG=info`, `VICTORY_RELAY=2` and `VICTORY_WIDE_BACK=1`.
`VICTORY_D3D12_DRED=light` is also in the list, but it only takes effect in a
`diagnostics` build (`--features diagnostics`); a plain release build ignores it.

The KBM icon file must be placed at `<runner>\data\kbm\input_icons_kbm.gfx`
yourself; it isn't distributed.

These are not defaults: the paths (`VICTORY_GAME_DIR`, `VICTORY_CACHE_DIR`,
`VICTORY_DATA_DIR`, `VICTORY_CONFIG`) and `VICTORY_RENDER_FPS_CSV`. The port
guard and port journal are not in the list either; they are on in the code
unless set to `0`.

These are also on in the code unless set to `0`, and each logs one startup line
(`<name> on` or `<name> off`):

- `VICTORY_SLOT_RETIRE`: freed dynamic descriptor slots retire the buffers they
  kept once the recording that used them cannot run again (from VIctory-NVIDIA
  `e164ff4f`).
- `VICTORY_OOM_RETRY`: when a state prelude's host list cannot be made or
  recorded with `E_OUTOFMEMORY`, drop the idle host lists, spare scratch chunks
  and free pooled preludes, and try once more before failing (the retry from
  VIctory-LITE `bd392f0`).
- `VICTORY_SEND_SPARE_SMALL`: on a PC with at most 20 GiB of RAM, keep at most
  128 MiB of submission send spares instead of 768 MiB (from VIctory-NVIDIA
  `158d3177`).
- `VICTORY_ROOM_REAL`: textures picked by index get no more room while the
  card's memory in use is within 256 MiB of its budget (or over it), even when
  free space in texture blocks would count as room (from VIctory-NVIDIA
  `de2d4ba1`).
- `VICTORY_LIMITS_LOG`: every 5 s, beside the card's clock line, one log line
  of what limits fps: frame ms, GPU busy %, the submitting thread's wait for
  the card (ms per frame), pipelines still compiling, dropped draws, VRAM and
  shared memory used/budget, the PC's free RAM and commit left (MB), and one
  word: `MEMORY-PAGING` (under 1 GB free RAM or under 2 GB commit left), else
  `SHADERS` (pipelines still compiling), else `GPU` (busy 85 % or more, or
  the wait a quarter of the frame or more), else `CPU-SUBMIT`. Log only.
- `VICTORY_WATER_TILES`: on a GPU of 32-lane waves (NVIDIA), the water's
  `CS_TransmissionVolumetrics_GenerateTiles` program reserves one tile slot per
  lane with its own atomic instead of the console's one wave-wide reservation
  of 64 lanes, so every water tile lands in exactly one of the two lists the
  tiled water light (`5dc3b25986622949`, `6f225b641c5b0708`) shades (ported
  from trustno1-coder/VIctory-NVIDIA `69e7e009`, GPL-3.0-or-later). Only that
  one shader container is changed, and only its shader cache key holds the
  switch. The first launch of this build re-translates all shaders once
  (translator source changed); after that, flipping `VICTORY_WATER_TILES`
  re-translates only the water container. The run log says
  `WATER-TILES rewrite applied ...` when it is translated, `WATER-TILES loaded
  from cache, rewrite=on|off` once a run when it comes from the cache, and
  `WATER-TILES NOT applied: ...` (a warning; the original shader is used) if
  the game's shader is not the one expected. Once a run, 30 s after the last
  shader translation, one line says how many shaders were translated and how
  long that took (`shader translation done: ...`; its start is the line
  `shader translation started`).

`VICTORY_SKIP_PIPELINES` (comma-separated 16-digit shader hashes; off unless
set) works in plain release builds, not only `diagnostics` builds: pipelines
using those shaders are never made and their draws and dispatches are dropped.
It logs one startup line, `VICTORY_SKIP_PIPELINES <hashes>` or
`VICTORY_SKIP_PIPELINES none`.

`VICTORY_STAGING_SPARES` sets how many empty 64 MiB staging blocks (the PC's
memory) stay for reuse: `2` by default (from VIctory-NVIDIA `227b7aad`), `8`
as before, at most `16`; unset or not a number means `2`. It logs one startup
line, `VICTORY_STAGING_SPARES <n>`.

Console defaults to series-s (pass `--console series-x` to override). The
launcher cannot pass flags, so it always runs series-s.

### Per-run log

Each run writes `<data dir>\logs\run-<secs>-<pid>.log`. The data dir defaults
to `%LOCALAPPDATA%\victory\data` (`VICTORY_DATA_DIR` overrides it;
`crates/victory-core/src/config.rs`). The file holds the same output as stderr,
without ANSI colour codes, and panics are logged to it. If the file cannot be
created, a warning is logged and the run continues without it. Logs are never
written into the repository. There is no rotation, so each run adds one file.

### Changes in this build

- `7058c33` Build A snapshot (user reports it reached Chapter 1).
- `4c2888b` Port guard fix (renderer port #6) and port journal fix (renderer
  port #7), both on by default. Set `VICTORY_PORT_GUARD=0` or
  `VICTORY_PORT_JOURNAL=0` to disable either one.
- `bee7e3d` README: credit original VIctory.
- `4430b50` Built-in run settings and series-s console default.
- `b5b31e9` Per-run log file for launcher runs.
- The upstream range `accf24b..c0fefb2` named in earlier versions of this file is
  not in this repository, so it has been removed.

### Testing notes

- `bee7e3d` (before the built-in defaults): launcher run of 452 s; exit
  `0x887A0005` during the prelude; peak about 20.7 GiB; freeMinMb 10.
- `4430b50` (Series S defaults): run of 369 s; the game exited when the user
  closed it; no crash recorded; peak 18.03 GiB; freeMinMb 2. Exit code not
  recorded.
- Build A (`Play-A.cmd`, user report): run of 1201 s; exit 0; peak 21,246 MiB.
- `b5b31e9`: release build passes with no warnings. The per-run log has not yet
  been seen from a launcher run.

Modified 2026-11-29.

## License

GPL-3.0-or-later, as VIctory. See [LICENSE](LICENSE).
