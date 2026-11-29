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

These are not defaults: the paths (`VICTORY_GAME_DIR`, `VICTORY_CACHE_DIR`,
`VICTORY_DATA_DIR`, `VICTORY_CONFIG`), `VICTORY_REPLACE_STREAMS`, and
`VICTORY_RENDER_FPS_CSV`. The port guard and port journal are not in the list
either; they are on in the code unless set to `0`.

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

Original README below

---

# VI-BR-PORT: a versão para placas de 8 GB

Camada de compatibilidade que roda no Windows, de forma nativa, a versão de
**Xbox Series X|S** (plataforma *Scarlett*, jogos feitos com o **GDK**) de um
título, a partir dos arquivos do próprio usuário. O código x86-64 do console
roda sem alteração dentro do nosso processo; por baixo dele ficam as bibliotecas
do sistema do console reescritas (HLE) e um back-end Direct3D 12 que recompila
os shaders da GPU do console (GFX10/RDNA2) para DXIL.

Este fork tem um alvo só: **placa NVIDIA de 8 GB com ondas de 32 lanes**
(testado numa RTX 4060 Ti) ligada a um **monitor 1080p**.

**Este repositório não contém arquivos, código ou recursos do jogo.** É preciso
ter a sua própria cópia. Nada aqui tem ligação com o desenvolvedor ou a
editora do jogo, nem é aprovado por eles.

## Onde está (2026-11-26)

A base foi trocada por uma que, na mesma placa de 8 GB, mostra rostos, pele,
cabelo e luz bem melhores. Por cima dela vieram os ajustes para NVIDIA de 8 GB.

| | Medido (RTX 4060 Ti 8 GB, i7-13700K, 1080p) |
|---|---|
| Imagem, perfil Series X | rostos e pele com textura, luz coerente nas cutscenes |
| fps, perfil Series X, release | ~5,6 (a placa sozinha leva ~105 ms por quadro) |
| Memória da placa, Series X | no limite; na prisão passa do orçamento e a textura borra |
| Perfil Series S, release, cutscene de abertura | imagem certa, boca animada, placa em 5,2 de 6,8 GB, ~18–19 fps (vídeo de abertura: 30 fps) |
| Perfil Series S, release, prisão (jogável, ~430 s depois do início) | ~14 fps, luz limpa com `VICTORY_AMBIENT=constant:0.1` |

**Ainda não está jogável.** O alvo é ter 15 fps ou mais, com imagem nítida, nas cutscenes e na prisão. Use o perfil Series S.

## O que este fork acrescenta

- **`VICTORY_RT_MISS=1`**: o teste de raio não acerta nada; sem a estrutura de ray
  tracing montada, as sombras de luzes locais saíam de lixo (rosto preto ou com "purpurina").
- **Skinning do ray tracing pulado** com `RT_MISS=1`: os 30 programas `CSComputeSkinning*`
  (`bvh_skinning`) refaziam a pose de todo personagem só para a estrutura de ray tracing,
  que ninguém usa assim, e eram a maior parte do tempo da placa (~6,8 → ~10,9 fps no
  Series S). `VICTORY_RT_SKIN=1` volta a rodá-los.
- **Assado de decoração do rosto reconhecido pelo nome** (`PS_DecorationBlend_*`,
  `PS_BakeDecorations_*`, 51 programas): a lista de 4 hashes deixava de fora o que
  faz os rostos da cutscene, e o rosto saía preto.
- **Listas de memória alterada compactadas em vez de apagadas** quando enchem: apagar
  deixava texturas com bytes velhos depois de a memória mudar.
- **Composição de planos do present** (Series S: o mundo e a interface em planos separados),
  enviada à frente como o present de um plano só, sem esperar a placa.
- **Boca e expressões dos rostos**: a rede que anima os rostos guarda os valores em buffers
  de 16 bits e a tradução os lia como zero nas tabelas de descritores; agora são movidos
  como inteiros de 16 bits e a boca abre e fecha nas falas.
- **Sombras em cascata exatas em placas de 32 lanes** (NVIDIA) e **views de textura
  escritas pela placa** copiadas da própria textura.
- **Janela "Brazil | VIctory"** com a logo do fork (`VICTORY_ICON`) e
  **`VICTORY_KEYS_FILE`**: uma tecla escrita num arquivo é apertada no jogo sem precisar
  de foco (para scripts que passam pelos termos e pelo seletor de conta).
- **Vídeo da abertura sem voltar quadros**: cada lista tem o seu próprio buffer de upload
  para os planos de vídeo escritos pela CPU; com vários quadros em voo, um quadro
  sobrescrevia o anterior e os letreiros da abertura voltavam no meio do fade.
- **Textura nova só aparece depois do upload** (`VICTORY_SHOW_AFTER`, agora ligado; `0`
  desliga): um pedaço reaproveitado do pool mostrava bytes velhos, e o banco do carro
  da abertura virava um quadriculado verde e azul.
- **Patches do título também no release** (`VICTORY_UPSCALER=6`: o upscaler do próprio
  jogo no Series S, já que os passes do FidelityFX não têm DXIL aqui).
- **Pipelines**: pilha de 64 MB para o compilador do driver da NVIDIA, compute começando
  na criação, espera de 500 ms só nos 60 primeiros quadros (8 ms depois) e uma pipeline
  atrasada segurando só o primeiro quadro que a pede.
- **wave64 em placas de 32 lanes**: programas que pediriam ondas de 64 lanes usam a forma larga.
- **DirectStorage** grava em páginas somente leitura como o motor do console.
- `VICTORY_NO_WATCHDOG`, `VICTORY_NULL_MAGENTA` (diagnóstico) e o teto de 262.144
  faixas remapeadas.

## Como rodar

```powershell
copy victory.example.toml victory.toml      # e aponte game_dir para a sua cópia
cargo build --locked --release -p victory
target\release\victory.exe shaders <os arquivos de shaders do jogo>
target\release\victory.exe run <o executável do jogo> --console series-s --execute
```

Configuração usada nas medições acima: `VICTORY_RT_MISS=1`, `VICTORY_RELAY=2`, `VICTORY_CARD_STEPS=2`,
`VICTORY_THIN=0`, `VICTORY_DISPLAY_MODE=1920x1080`, `VICTORY_PIPELINE_BOOK=1`,
`VICTORY_MEMORY_CARD_MB=1024`, `VICTORY_UPSCALER=6` (Series S). Não ligue
`VICTORY_THIN=1` numa NVIDIA (o fps cai a menos da metade).
`VICTORY_AMBIENT=constant:0.1`: sem raios, as sondas de luz indireta deixam blocos
coloridos nas paredes (a mancha roxa da cela); uma luz indireta constante e fraca tira
os blocos e mantém a noite escura. A estimativa (`VICTORY_AMBIENT=<número>`) posteriza
paredes e pele, e níveis constantes altos deixam a noite clara como dia.

## Licença

GPL-3.0-or-later, como o VIctory. Ver [LICENSE](LICENSE).
