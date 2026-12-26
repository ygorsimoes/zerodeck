# Bloco 14d — DX/UX: um comando para rodar no Steam Deck e um comando para instalar

Base: `369c5d3` (`wip(blood): zd-dx2 partial work before orca restart`), branch
`ygorsimoes/zd-dx2-wip` (PR #127, base `refactor/zerodeck-blood`). Este relatório cobre o
fechamento do bloco 14d sobre o trabalho parcial já presente no WIP.

## Arquivos alterados

| Arquivo | O que foi feito |
|---|---|
| `scripts/dev-run.sh` | Script executável (222 linhas) de um comando para detectar ambiente, usar Blood nativo ou a imagem `tools/blood/Dockerfile`, preparar o dev home, compilar `daemon.main` + `zerodeck_cli.main`, subir `zerodeckd` em `127.0.0.1:1337` com `/healthz`, trap de `Ctrl-C` e mensagens de erro com próxima ação; `--home`, `--root`, `--port`, `--build-only`, `--check`, `--docker`, `--native`, `--help`. Endurecido: portas com zero à esquerda rejeitadas, checkout/home/cache sem escrita falham com próxima ação, cache de pacotes só é montado se já existir no host (Docker não cria diretório root-owned). |
| `deploy/update/install.sh` | UI/UX do instalador de release sem mudar o contrato: comentário do topo aponta o helper Blood `apps/installer`; mensagens humanas (`Downloading...`, `Verifying the installer SHA-256...`, `Installing ZeroDeck <tag>...` / `Checking the signed install plan...`); resumo final `ZeroDeck installed. Run zerodeck doctor to verify the service.`; `--help` no stdout, curto e legível; `--uninstall` documentado no help e com erro explícito (o helper Blood não tem subcomando de remoção). |
| `scripts/install.sh` | Wrapper de checkout para `deploy/update/install.sh`; comentário corrigido (o template só é executável depois que o packaging preenche `__ZERODECK_*__`; `--help` funciona direto do repo). |
| `docs/guides/developer-quickstart.md` | Guia curto em inglês (69 linhas) com pré-requisitos, clone → `./scripts/dev-run.sh`, portas/home/flags, `--check`, instalação/`--dry-run`/desinstalação e troubleshooting de 4 itens (sem Docker/Blood, sem internet, porta ocupada, CEF). |

`justfile`, `.github/`, `crates/`, `apps/*`, `packages/*` e `README.md` **não foram editados**.
(`deploy/update/install.sh` é o script de release pedido no item 2.)

## Comandos exatos

```bash
./scripts/dev-run.sh              # roda localmente no Steam Deck (Docker ou Blood nativo)
./scripts/dev-run.sh --check      # blood check + blood test --engine native
./scripts/dev-run.sh --help
./scripts/install.sh --dry-run --help
```

## Saídas capturadas

### `./scripts/dev-run.sh --help`

```text
usage: ./scripts/dev-run.sh [options]

Build and run ZeroDeck locally on 127.0.0.1:1337 (no root required).

  --home DIR      Dev home for plugins, settings and binaries (default: ./.dev-home)
  --root DIR      Repository root containing workspace.blood (default: script's parent)
  --port N        Loopback port for zerodeckd (default: 1337 or $SERVER_PORT)
  --build-only    Build the daemon and CLI, then exit
  --check         Run `blood check` and `blood test --engine native`, then exit
  --docker        Use the pinned Blood container even if Blood is installed
  --native        Use host Blood; never start Docker
  -h, --help      Show this message

Examples:
  ./scripts/dev-run.sh                 # build and run on http://127.0.0.1:1337
  ./scripts/dev-run.sh --check         # typecheck + native tests
  ./scripts/dev-run.sh --port 1338 --home /tmp/zd-dev
```

### `./scripts/install.sh --dry-run --help`

```text
Install ZeroDeck on this Steam Deck with one command.

usage: install.sh [options]

  --channel stable|beta|testing   Signed channel (default: stable)
  --beta                          Alias for --channel beta
  --version vX.Y.Z                Install one exact signed release descriptor
  --pr N                          Install the official baseline, then switch to PR N
  --full                          Require the PR preview to be full scope (with --pr)
  --check, --dry-run              Verify the signed manifest and print the plan; change nothing
  --json                          Machine-readable check plan (with --check)
  --yes                           Skip the confirmation prompt
  --quiet                         Suppress plan and progress (with --yes)
  --verbose                       Print preflight and download details
  --no-color                      Use plain output
  --force-reinstall               Run the host transaction for the same version
  --trusted-root PATH             Use another pinned keys file (default: embedded keys)
  --metadata-url URL              Signed channel directory
  --targets-url URL               Release asset directory
  --allow-http                    Allow plain HTTP (local tests only)
  -h, --help                      Show this message

After installing, run `zerodeck doctor` to verify the service.
To remove ZeroDeck later, run uninstall.sh (or `zerodeck uninstall` once installed).
```

### `./scripts/dev-run.sh --check`

```text
dev-run: Ubuntu · docker toolchain · verifying pinned Blood packages...
pkg: 4 verified dependencies
dev-run: running blood check...
ok: check
dev-run: running blood test --engine native...
ok listed=0 picked=394 executed=394 passed=394 failed=0 skipped=0 refused=0
dev-run: checks passed (Ubuntu, docker).
check_exit=0
```

### Build e execução reais (`--build-only` + daemon em primeiro plano)

```text
$ ./scripts/dev-run.sh --build-only --home /tmp/opencode/zd-dev-home
dev-run: Ubuntu · docker toolchain · verifying pinned Blood packages...
pkg: 4 verified dependencies
dev-run: Ubuntu · docker toolchain · building daemon and CLI...
ok: built daemon.main -> /dev-home/bin/zerodeckd
ok: built zerodeck_cli.main -> /dev-home/bin/zerodeck
dev-run: built /tmp/opencode/zd-dev-home/bin/zerodeckd and /tmp/opencode/zd-dev-home/bin/zerodeck

$ ./scripts/dev-run.sh --home /tmp/opencode/zd-dev-home --port 18340
...
zerodeckd starting version=0.1.7 plugins_dir=/tmp/opencode/zd-dev-home/plugins discovered=0 python_host_ready=true
zerodeckd listening on http://127.0.0.1:18340
dev-run: ready — zerodeckd is running at http://127.0.0.1:18340 (home: /tmp/opencode/zd-dev-home). Press Ctrl-C to stop.
# curl -fsS http://127.0.0.1:18340/healthz => ok
# SIGTERM/SIGINT no script: zerodeckd draining/stopped, "dev-run: stopped.", exit 130
```

### Instalador renderizado (smoke local sem root)

Foi gerada uma cópia temporária de `deploy/update/install.sh` com `TAG`, `HELPER_SHA256` e
`EMBEDDED_KEYS` preenchidos e um helper falso servido por HTTP local (`--allow-http`):

- `--dry-run --yes`: imprime `Downloading...`, `Verifying the installer SHA-256...`,
  `Checking the signed install plan...`, repassa `install --keys <tmp>/trusted-root.json --dry-run --yes ...` e **não** imprime o resumo final.
- instalação normal: imprime `Installing ZeroDeck v9.9.9...` e o resumo
  `ZeroDeck installed. Run zerodeck doctor to verify the service.` no stdout.
- `--quiet --yes`: nenhuma saída do wrapper.
- digest divergente: falha antes de executar o helper com
  `the downloaded installer does not match install.sh; nothing was run` + próxima ação.
- `--uninstall`: `error: --uninstall is handled by uninstall.sh, not the installer helper` + próxima ação, exit 1.

### Sintaxe / shellcheck

```text
$ bash -n scripts/dev-run.sh scripts/install.sh deploy/update/install.sh
syntax-ok
$ command -v shellcheck
# shellcheck não está instalado no ambiente; não foi executado.
```

## Patch proposto para `justfile` (não aplicado — bloco 14b/`zd-ci`)

Inserir após a receita `dev:` (linha 86, antes do comentário de `qam-probe` na linha 87):

```diff
--- a/justfile
+++ b/justfile
@@ -82,6 +82,18 @@ test-recovery:
 # Run zerodeckd from source on 127.0.0.1:1337, using ./.dev-homebrew as its home
 [group('dev')]
 dev:
     {{ if native == "true" { "UNPRIVILEGED_PATH=\"$PWD/.dev-homebrew\" PYTHONPATH=hosts/python cargo run --bin zerodeckd" } else { "docker compose run --rm --service-ports daemon" } }}
 
+# Run ZeroDeck locally on a Steam Deck with one command (Blood toolchain)
+[group('dev')]
+run:
+    ./scripts/dev-run.sh
+
+# Typecheck and run the Blood native test suite
+[group('dev')]
+run-check:
+    ./scripts/dev-run.sh --check
+
+# Preview the release installer plan from a checkout (requires rendered template)
+[group('dev')]
+install-local:
+    ./scripts/install.sh --dry-run
+
 # Probe Steam's loopback CEF targets (development only; not part of the release)
 [group('dev')]
 qam-probe *args:
```

Observação: `./scripts/install.sh --dry-run` direto do checkout falha fechado com
`installer tag is not embedded; next: download install.sh from a GitHub release; this file is the
source template` (exit 1), porque `deploy/update/install.sh` é o template com placeholders. Se o
`install-local` precisar rodar de verdade sem release, o `zd-ci`/14b deve decidir entre apontar para
`./scripts/install.sh --help` ou renderizar o template a partir de um fixture (sem burlar o
digest/assinatura). `--help` funciona hoje pelo wrapper.

## Proposta para `README.md` (não aplicada — `zd-docs`)

Substituir o bloco atual de `## Development` (linhas ~139–159) ou inserir logo após o bloco `just dev`:

```markdown
### Quick start (developer)

```bash
git clone https://github.com/ygorsimoes/zerodeck.git && cd zerodeck
./scripts/dev-run.sh              # Blood toolchain, zerodeckd on http://127.0.0.1:1337
./scripts/dev-run.sh --check      # blood check + blood test --engine native
```

No root is needed; the dev home is `./.dev-home` (`--home DIR` to move it). Install on a Deck with
`install.sh` and read [the developer quickstart](docs/guides/developer-quickstart.md) for flags,
uninstall and troubleshooting.
```

## O que falta para 14b/13b (não alterado neste bloco)

1. **Release ainda empacota o helper Rust, não o Blood.** `Dockerfile:214` compila
   `cargo ... --bin zerodeck-install` e `Dockerfile:239` copia o binário Rust para
   `/usr/local/lib/zerodeck/bin/zerodeck-install`; `crates/zerodeck-release/src/package.rs:225`
   copia exatamente esse caminho do container. Falta um estágio Blood que rode
   `blood build installer.main -o ...` (a partir de `apps/installer`) e o pipeline
   (`.github/workflows/release-pipeline.yml`/`ci.yml`/`preview.yml`) consumir esse binário.
   O nome do asset (`zerodeck-install-linux-x86_64`) e a injeção de `HELPER_SHA256` em
   `deploy/update/install.sh` não precisam mudar.
2. **Contrato do helper Blood em `apps/`:** `apps/installer/cli.blood` aceita
   `verify|plan|install|host` e as flags que `install.sh` repassa (`--keys`, `--channel`,
   `--beta`, `--version`, `--pr`, `--full`, `--check/--dry-run`, `--json`, `--quiet`,
   `--verbose`, `--no-color`, `--yes`, `--force-reinstall`, `--metadata-url`, `--targets-url`,
   `--allow-http`). Porém `apps/installer/main.blood` `run_install` neste WIP ainda é stub offline
   (recusa rede/elevação e só aceita `--yes`/TTY); implementar a instalação de rede + elevação
   equivalente ao contrato atual é trabalho de 13b/14b. `uninstall` **não** existe no helper
   (subcomandos só `verify|plan|install|host`), por isso `install.sh` orienta `uninstall.sh` /
   `zerodeck uninstall` e `--uninstall` falha com próxima ação.
3. **Textos que ainda dizem “Rust installer”:** `deploy/update/RELEASE.md:15` e `:153`,
   `deploy/update/ARCHIVE-README.md.in:11` e `:13`, `docs/guides/steamdeck.md:49`,
   `crates/zerodeck-release/src/assets.rs:15`, `crates/zerodeck-release/src/channel.rs:120`.
   Atualizar junto com o pipeline de release para nomear o helper Blood.
4. **`.gitignore` não ignora `.dev-home/`** (só `.dev-homebrew/` na linha 24). Depois do primeiro
   build, `.dev-home/bin/zerodeckd` e `zerodeck` aparecem como untracked; adicionar `.dev-home/` ao
   `.gitignore`.
5. **Docs map:** `docs/README.md` e `docs/guides/meta.json` ainda não listam
   `docs/guides/developer-quickstart.md`; o `zd-docs` deve incluir o link na tabela de contribuição
   e nos guides.

## Diff stat

```text
# cumulativo desde o pai do WIP (369c5d3^), incluindo o fechamento 14d:
 deploy/update/install.sh            |  86 ++++++++++----
 docs/guides/developer-quickstart.md |  69 +++++++++++
 scripts/dev-run.sh                  | 222 ++++++++++++++++++++++++++++++++++++
 scripts/install.sh                  |  11 ++
 4 files changed, 365 insertions(+), 23 deletions(-)
```

(o commit `feat(dx): ...` deste worker tem o diff incremental sobre `369c5d3`; o total do bloco
inclui o WIP parcial de `369c5d3`.)
