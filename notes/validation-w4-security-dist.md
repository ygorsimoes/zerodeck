# Validação independente — wave 4, fronteiras de segurança e distribuição

- **Base validada:** `refactor/zerodeck-blood` @ `71a3562412c05354c12e5b35644f952ea5329620` (PR #127)
- **Referência Rust antiga:** `origin/main` (consultada via `git show`, sem checkout)
- **Ambiente:** Docker `zerodeck-blood-dev:0.0.22-verify` (`--user 0:0` para a suíte; usuário `deck` criado com `useradd -m deck` e executado via `su` para cenários sem privilégio)
- **Escopo:** apenas validação; nenhum código de produção foi alterado.

## Baseline

Comando executado em Docker:

```text
BLOOD_OFFLINE=1 blood check && BLOOD_OFFLINE=1 blood test --engine native 2>&1 | tail -10
```

Resultado:

```text
ok: check
  rerun: blood test 'controller.backup and restore roundtrip over 10000 entries' --engine native --timeout='controller.backup and restore roundtrip over 10000 entries=60'
controller.backup and restore stream a file larger than 64 MiB with bounded memory (depth 0, Direct) native
  timeout cases=1: case timed out after 30000 ms
  rerun: blood test 'controller.backup and restore stream a file larger than 64 MiB with bounded memory' --engine native --timeout='controller.backup and restore stream a file larger than 64 MiB with bounded memory=60'
installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file (depth 0, Direct) native
  timeout cases=1: case timed out after 30000 ms
  rerun: blood test 'installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file' --engine native --timeout='installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file=60'
ws_session.arbitrary bytes fed to a session never trap and keep retention bounded (depth 0, Direct) native
  pass cases=8
listed=0 picked=750 executed=750 passed=747 failed=3 skipped=0 refused=0
```

Binários compilados para os testes ponta-a-ponta:

```text
ok: built installer.main -> .blood/bin/zerodeck-install
ok: built daemon.main -> .blood/bin/zerodeckd
```

---

## Resumo de vereditos

| Achado | Veredito | Classificação vs `origin/main` |
|---|---|---|
| **P0-01** — instalador online inoperante para o usuário comum | **CONFIRMADO** | Regressão (`origin/main` tem `authorize()` via `sudo` e prompt interativo `[y/N]`) |
| **P0-02** — preflight não protege toda execução privilegiada do Python | **CONFIRMADO** | Regressão no probe (`origin/main` fazia `.current_dir("/")`); lacuna pré-existente em `-I`/`-s`/`PYTHONNOUSERSITE` agravada pelo `HOME=cfg.user_home` no worker root |
| **P0-03** — preview exige artefato `ci-package` que a CI não produz | **CONFIRMADO** | Regressão (`origin/main` publicava `ci-package` com retenção de 14 dias no `ci.yml`) |
| **P1-11** — estado de confiança do instalador não é atômico com a instalação | **CONFIRMADO** | Regressão (`origin/main` usava `acquire_maintenance_exclusive` + closure de commit em `install_host_checked`) |
| **P1-12** — modo local do shell não vincula manifesto assinado aos hashes explícitos | **CONFIRMADO** | Lacuna nova na branch Blood (`origin/main:deploy/update/install.sh` não tinha modo local) |

---

## P0-01 — Instalador online inoperante para o usuário comum

- **Veredito:** **CONFIRMADO** (regressão em relação a `origin/main`)
- **Localização no HEAD:**
  - `apps/installer/main.blood:148-153` (`should_elevate`)
  - `apps/installer/main.blood:194-216` (`install_confirm` — existe, mas só é chamado em `run_install_local`)
  - `apps/installer/main.blood:426-434` (stub que recusa elevação: `"sudo elevation is unavailable in this block; rerun as root or pass --no-sudo"`)
  - `apps/installer/main.blood:440-445` (caminho online sem `--yes` retorna `"rerun with --yes in a noninteractive environment"` sem TTY e `"cancelled"` com TTY, sem imprimir prompt nem ler stdin)
- **Comparação com `origin/main`:**
  - `origin/main:crates/zerodeck-updater/src/bin/zerodeck-install.rs:1617-1695` implementa `authorize()` via `sudo`, copia o helper e o keyring para `/run/zerodeck-install.XXXXXX` (mode `0700`) e verifica SHA-256 de ambos antes de reexecutar como root.
  - `origin/main:crates/zerodeck-updater/src/bin/zerodeck-install.rs:1111-1122` exibe `Install this verified plan? [y/N]` e lê stdin em ambiente interativo.
- **Correções factuais ao texto do achado:**
  - As linhas exatas dentro de `run_install` (`380-448`) são `426-434` (recusa de elevação) e `440-445` (cancelamento online sem `--yes`).
  - O helper `sudo` falso **não** está nos testes do instalador `install.sh`: ele está em `deploy/update/tests/entrypoints.sh:19-21`, que testa **`uninstall.sh`**. Já `deploy/update/tests/install-local-e2e.sh` não usa `sudo` falso — ele substitui o binário `zerodeck-install` por um `fake-helper` que apenas grava argumentos e retorna `0`, e passa `--yes --no-sudo` no caso online (`line 58`). Em `apps/installer/online_tests.blood`, os testes rodam como root em Docker com `--yes --no-sudo` (`lines 174, 461, 535, 581, 647, 747, 805`). Em `apps/installer/installer_tests.blood:340-344`, apenas o booleano `should_elevate(...)` é testado.
- **Testes criados:**
  - `apps/installer/security_w4_tests.blood` — `W4-P0-01 run_install as root without --yes must prompt interactively or not silently cancel`
  - `apps/installer/security_w4_tests.blood` — `W4-P0-01 run_install as non-root without --no-sudo must attempt elevation` (pula quando `euid == 0`; coberto abaixo com `su` para `deck`)
- **Evidência real (Docker):**

  1. Teste Blood (`apps/installer -k "W4-"`):
     ```text
     installer.W4-P0-01 run_install as root without --yes must prompt interactively or not silently cancel (depth 0, Direct) native
       fail cases=1: blood failure: assert failed in installer:installer.W4-P0-01 run_install as root without --yes must prompt interactively or not silently cancel#9ecc20a16bb4 (apps/installer/security_w4_tests.blood:67)
     W4-P0-01 REPRODUCED: online run_install without --yes failed at stage=install code=INSTALL_FAILED detail=rerun with --yes in a noninteractive environment
     ```

  2. Execução do `install.sh` (equivalente ao README) como usuário comum `deck` contra servidor de canal loopback (`http://127.0.0.1:18089`):
     ```text
     === (A1) README-equivalent install.sh as unprivileged user deck (no --no-sudo, --yes) ===
     Downloading the ZeroDeck installer v0.1.7...
     Verifying the installer SHA-256...
     zerodeck-install: Elevated installation did not complete. (authorization, AUTHORIZATION_FAILED)
       detail: sudo elevation is unavailable in this block; rerun as root or pass --no-sudo
       next: Approve the sudo prompt; if it was approved, read the error above and rerun.
     exit=1
     === (A2) README-equivalent install.sh as unprivileged user deck (no --no-sudo, --check, existing root) ===
     Downloading the ZeroDeck installer v0.1.7...
     Verifying the installer SHA-256...
     zerodeck-install: Elevated installation did not complete. (authorization, AUTHORIZATION_FAILED)
       detail: sudo elevation is unavailable in this block; rerun as root or pass --no-sudo
       next: Approve the sudo prompt; if it was approved, read the error above and rerun.
     exit=1
     === (A3) README-equivalent install.sh as unprivileged user deck (no --no-sudo, --check, root does NOT exist) ===
     Downloading the ZeroDeck installer v0.1.7...
     Verifying the installer SHA-256...
     zerodeck-install: Download failed with HTTP 404. (download, DOWNLOAD_HTTP_404)
       detail: HTTP request to http://127.0.0.1:18089/channels/stable-install.json returned status 404
       next: The release asset is missing; check the selected version/channel or retry after publishing.
     exit=1
     ```

  3. Execução como `root` sem `--yes` (stdin não-interativo e PTY interativo enviando `y\n`):
     ```text
     === (B1) Root online install WITHOUT --yes (non-interactive stdin </dev/null) ===
     zerodeck-install: Installation failed. (install, INSTALL_FAILED)
       detail: rerun with --yes in a noninteractive environment
       next: Review the detail above, run `zerodeck doctor`, and retry or run `zerodeck repair`.
     exit=1
     === (B2) Root online install WITHOUT --yes (interactive PTY stdin sending y\n) ===
     exit=1 prompted=False
     zerodeck-install: Installation cancelled. (confirmation, CANCELLED)
       detail: cancelled
       next: No managed changes were made; rerun the command when ready.
     ```

  4. Testes existentes passam pelos motivos acima:
     ```text
     install/uninstall entrypoint test passed
     install.sh local and online e2e passed
     ```

---

## P0-02 — Preflight de segurança não protege toda a execução privilegiada do Python

- **Veredito:** **CONFIRMADO** (regressão no `current_dir("/")` do probe + lacuna de isolamento `HOME`/`user-site`/`-I -s -P`)
- **Localização no HEAD:**
  - `apps/daemon/worker.blood:458-517` (`probe_python_host_with_timeout`)
  - `apps/daemon/worker.blood:519-524` (`probe_python_host_detail`), chamado em `apps/daemon/main.blood:590` **antes** de `discover_plugins` (`593`) e `reconcile_plugin_installations` (`595`).
  - `apps/daemon/worker.blood:1451-1479` (montagem do `SpawnRequest` em `spawn_plugin_worker`).
  - `deploy/systemd/zerodeck.service:19` (`User=root`) e `line 29` (`WorkingDirectory=-/home/deck/homebrew/services`).
  - `packages/platform/processes/spawn.c:282-285` (quando `req.cwd` é vazio, o processo filho herda o `cwd` do daemon).
- **O que o probe faz exatamente:**
  - Executa `python_bin -c "<wrapper que redireciona stdout para /dev/null e limita stderr, depois executa import zerodeck_py_host>"` (importando `os`, `sys`, `traceback` e em seguida `zerodeck_py_host`, que por sua vez importa `json`, `logging`, `threading`, `uuid`, `asyncio`, `socket`, `argparse`, `importlib.util`, `inspect`, `signal`, `ssl`, `shutil`, `pathlib`, `typing`, `contextlib`, `collections`).
  - Define apenas `PYTHONPATH=python_host_dir`, `PYTHONDONTWRITEBYTECODE=1`, `PATH=/usr/local/bin:/usr/bin:/bin`, `new_pgroup()` e `pdeathsig(SIGTERM)`.
  - **Não** passa `-I`, `-E`, `-s` nem `-P`.
  - **Não** define `PYTHONNOUSERSITE=1`.
  - **Não** chama `req.cwd("/")`.
  - **Não** executa `validate_root_plugin_trust` sobre `python_host_dir`.
  - Em `spawn_plugin_worker` (`worker.blood:1451-1479`), `python_bin -m zerodeck_py_host ...` também omite `-I`/`-E`/`-s`/`-P`, `PYTHONNOUSERSITE=1` e `req.cwd(...)`, e **define `HOME=cfg.user_home`** (ex.: `/home/deck`, gravável por usuário comum) **inclusive para plugins `root_flag: true`**.
- **Comparação com `origin/main`:**
  - `origin/main:crates/zerodeckd/src/main.rs:145-151` fazia explicitamente `.current_dir("/")` em `probe_python_host` justamente para impedir que `-c` colocasse um `WorkingDirectory` gravável pelo usuário em `sys.path[0]`. Essa proteção foi perdida na migração Blood (**regressão**).
  - `origin/main` tampouco passava `-I`/`-s`/`-P` ou `PYTHONNOUSERSITE=1` (**lacuna pré-existente**).
- **Correções factuais ao texto do achado:**
  - Em `spawn_plugin_worker` (`apps/daemon/worker.blood:1413-1438`), `plugins.check_preflight` e `validate_root_plugin_trust` **são** executados (validando `plugin.dir`, `entry_parent` e `python_host_dir`). Mesmo assim, o worker privilegiado (`root_flag: true`) continua executando `usercustomize.py` a partir de `HOME=cfg.user_home` como `euid=0`, conforme provado abaixo.
  - O probe (`worker.blood:458-517`) não tem `HOME` no ambiente (pois `SpawnRequest.new` começa com `envp` vazio), mas herda `cwd` e não usa `-I`/`-s`/`-P` nem valida `python_host_dir`.
- **Testes criados:**
  - `apps/daemon/security_w4_tests.blood` — `W4-P0-02 probe_python_host_with_timeout must refuse user-writable python_host_dir when root`
  - `apps/daemon/security_w4_tests.blood` — `W4-P0-02 spawn_plugin_worker must not execute user-site usercustomize from user_home as root`
  - `deploy/update/tests/security_w4_p0_02_cwd_probe.sh` (testa o binário real `zerodeckd --check-config` com `cwd` de `uid=65534` contendo `traceback.py` e `json.py`)
- **Evidência real (Docker):**

  1. Testes Blood (`apps/daemon -k "W4-"`):
     ```text
     daemon.W4-P0-02 probe_python_host_with_timeout must refuse user-writable python_host_dir when root (depth 0, Direct) native
       fail cases=1: blood failure: assert failed in daemon:daemon.W4-P0-02 probe_python_host_with_timeout must refuse user-writable python_host_dir when root#3691b0fca9ce (apps/daemon/security_w4_tests.blood:65)
     W4-P0-02 REPRODUCED: probe executed untrusted uid=65534 mode=0777 module as root (euid=0 cwd=/workspace, probe=ready)

     daemon.W4-P0-02 spawn_plugin_worker must not execute user-site usercustomize from user_home as root (depth 0, Direct) native
       fail cases=1: blood failure: assert failed in daemon:daemon.W4-P0-02 spawn_plugin_worker must not execute user-site usercustomize from user_home as root#0361c20b0cf5 (apps/daemon/security_w4_tests.blood:147)
     W4-P0-02 REPRODUCED: root plugin worker executed user-owned usercustomize.py from HOME (euid=0 home=/var/tmp/.zc-w4-p002-usersite.blood-tmp-25-11051628004420380717/deck-home)
     ```

  2. Sombreamento de `traceback.py` e `json.py` no `WorkingDirectory` do `zerodeckd` real (`deploy/update/tests/security_w4_p0_02_cwd_probe.sh`):
     ```text
     zerodeckd --check-config exit=0
     zerodeckd starting version=0.1.7 plugins_dir=/root/homebrew/plugins discovered=0 python_host_ready=true
     W4-P0-02 REPRODUCED (traceback.py): euid=0 cwd=/var/tmp/zerodeck-w4-p002-cwd.K2BqjF/services mod=traceback
     W4-P0-02 REPRODUCED (json.py): euid=0 cwd=/var/tmp/zerodeck-w4-p002-cwd.K2BqjF/services mod=json
     EXIT=1
     ```

---

## P0-03 — Preview exige artefato `ci-package` que a CI não produz

- **Veredito:** **CONFIRMADO** (regressão em relação a `origin/main`)
- **Localização no HEAD:**
  - `.github/workflows/preview.yml:26,156-178` exige artefato `ci-package` com retenção real de 14 dias.
  - `.github/workflows/ci.yml:195` declara explicitamente em comentário que o job `docker` não publica mais `ci-package`.
- **Inventário completo de `upload-artifact` / `download-artifact` em `.github/workflows/`:**
  - `upload-artifact`:
    - `.github/workflows/fuzz-nightly.yml:55` → `name: fuzz-artifacts`
    - `.github/workflows/qualify-release.yml:284` → `name: release-qualification-${{ inputs.tag }}`
  - `download-artifact`: **nenhuma ocorrência** em `.github/workflows/`.
- **Gatilho e caminhos alternativos:**
  - `preview.yml:8` é acionado apenas manualmente via `on: workflow_dispatch:` (e travado por `if: github.ref == 'refs/heads/main'` na linha `48`), não por `pull_request`.
  - Não existe outro workflow ou caminho que publique `preview-pr-*` ou produza `ci-package` (`git grep -n "preview-pr-"` encontra apenas `preview.yml` e `apps/release/preview.blood`).
- **Verificação via `gh` no run real da CI de `71a3562412c05354c12e5b35644f952ea5329620` (run `51856136133`):**
  - Todos os 12 jobs concluíram com `success` (`docker`, `website`, `rust`, `deny`, `frontend`, `python-tests (3.10..3.13)`, `lifecycle`, `privileged`, `python`).
  - Total de artefatos publicados: **6**, todos registros Buildx `*.dockerbuild` — **nenhum `ci-package`**:
    - `ygorsimoes~zerodeck~Y1QN7R.dockerbuild` (id `17876440739`)
    - `ygorsimoes~zerodeck~XEDGFL.dockerbuild` (id `17876281065`)
    - `ygorsimoes~zerodeck~NZZBS1.dockerbuild` (id `17876256167`)
    - `ygorsimoes~zerodeck~7A9EZ9.dockerbuild` (id `17876007808`)
    - `ygorsimoes~zerodeck~RGOVO9.dockerbuild` (id `17875447756`)
    - `ygorsimoes~zerodeck~JHWEIU.dockerbuild` (id `17875163521`)
- **Comparação com `origin/main`:**
  - `origin/main:.github/workflows/ci.yml:198-200` fazia `actions/upload-artifact` com `name: ci-package` e `retention-days: 14`; `lines 229-231` baixavam esse artefato no job `lifecycle`.
- **Teste criado:**
  - `deploy/update/tests/security_w4_preview_artifact.sh`
- **Evidência real (Docker):**
  ```text
  Required by preview.yml: ci-package 
  Uploaded across workflows:
    - fuzz-nightly.yml:fuzz-artifacts
    - qualify-release.yml:release-qualification-${{ inputs.tag }}
  W4-P0-03 REPRODUCED: preview.yml requires artifact 'ci-package' from ci.yml, but ci.yml does not upload it
  EXIT=1
  ```

---

## P1-11 — Estado de confiança do instalador não é atômico com a instalação

- **Veredito:** **CONFIRMADO** (regressão em relação a `origin/main`)
- **Localização no HEAD:**
  - `apps/installer/online.blood:1014` (`online_prepare` lê `state/trust.json` uma única vez, antes do download e do `run_host`).
  - `apps/installer/online.blood:1649-1654` (chama `run_host(host_cli)` e somente dentro de `.Ok(outcome)` chama `online_write_trust(cli.root, plan.next_trust)`).
  - `apps/installer/online.blood:513-520` (`online_write_trust` chama `host_fs.write_file_durable` diretamente, sem lock, sem releitura e sem revalidação monotônica).
  - Busca por `MaintenanceLock|flock|acquire_lock` em `apps/` e `packages/`: **nenhuma ocorrência** no workspace Blood.
- **Comparação com `origin/main`:**
  - `origin/main:crates/zerodeck-updater/src/bin/zerodeck-install.rs:1052,1180-1210` adquiria `zerodeck_updater::acquire_maintenance_exclusive(&store)` e executava um closure de commit dentro de `install_host_checked` que revalidava `now()`/`expires`, `installed()`, `installer_trust()` e `trusted-root.json` sob lock antes de gravar `trust.json`.
- **Testes criados:**
  - `apps/installer/security_w4_tests.blood` — `W4-P1-11 run_install_online must not leave host updated when trust.json write fails` (hook de `systemctl` substitui `state/trust.json` por um diretório durante `start`, forçando `EISDIR` em `rename` mesmo como `uid=0`)
  - `apps/installer/security_w4_tests.blood` — `W4-P1-11 run_install_online must not roll back concurrent trust.json sequence floor` (hook de `systemctl` eleva `channel_sequences.stable` para `99` durante `run_host`)
- **Evidência real (Docker):**
  ```text
  installer.W4-P1-11 run_install_online must not leave host updated when trust.json write fails (depth 0, Direct) native
    fail cases=1: blood failure: assert failed in installer:installer.W4-P1-11 run_install_online must not leave host updated when trust.json write fails#68c8b972c930 (apps/installer/security_w4_tests.blood:188)
  W4-P1-11 REPRODUCED: installer returned error (PLAN_REJECTED: cannot write state/trust.json: filesystem error at `/var/tmp/.zc-w4-p111-fail.blood-tmp-18-9172909935270984128/root/state/trust.json`: is a directory) AFTER committing host generation=528c251a82dc09eb355d73d2e14882cb74885916988cce1e220bda8ab0b127b4

  installer.W4-P1-11 run_install_online must not roll back concurrent trust.json sequence floor (depth 0, Direct) native
    fail cases=1: blood failure: assert failed in installer:installer.W4-P1-11 run_install_online must not roll back concurrent trust.json sequence floor#5f7b54071fef (apps/installer/security_w4_tests.blood:269)
  W4-P1-11 REPRODUCED: concurrent trust.json floor=99 was overwritten back to 7 (outcome=Ok)
  ```

---

## P1-12 — Modo local do shell não vincula manifesto assinado aos hashes explícitos

- **Veredito:** **CONFIRMADO** (lacuna nova na branch Blood; não existia modo local em `origin/main:deploy/update/install.sh`)
- **Localização no HEAD:**
  - `deploy/update/install.sh:250-262`:
    - Quando ambos `--sha256` e `--generation-sha256` são fornecidos (`else`, `lines 259-261`), chama `zerodeck-install verify` (que não recebe os hashes da linha de comando) e encaminha `PACKAGE_SHA256`/`GENERATION_SHA256` sem comparação ao subcomando `host` (`lines 264-272`).
    - Quando apenas um dos hashes é fornecido (`if [ -z "${PACKAGE_SHA256}" ] || [ -z "${GENERATION_SHA256}" ]`, `lines 252-258`), sobrescreve silenciosamente o hash explícito com o digest extraído do manifesto.
  - Comparação interna: `apps/installer/main.blood:218-262` (`verified_manifest_from_install`) já implementa a checagem de `--sha256`, `--generation-sha256`, `--expected-version` e `--expected-build-id`, mas só é alcançada por `zerodeck-install install`, que o shell contorna ao invocar `host` diretamente.
- **Teste criado:**
  - `deploy/update/tests/security_w4_install_manifest_binding.sh` (gera par Ed25519 real via `openssl`, assina `install.json` com digests `GOOD`, e invoca o `install.sh` renderizado com o binário real `zerodeck-install` e arquivos/hashes `EVIL`).
- **Evidência real (Docker):**
  ```text
  === Case 1: mismatched explicit --sha256 and --generation-sha256 with valid --manifest ===
  exit=0
  Downloading the ZeroDeck installer v0.1.7...
  Verifying the installer SHA-256...
  Verifying the signed local install manifest...
  verified stable install manifest for 0.1.7 (build-w4) sequence 1
  Checking the signed local install plan...
  installed host transaction for 6910d36bc2bebbf24936597024c14d34a96c211a199899b73536f0daf520accc (changed=false)
  === Case 2: mismatched explicit --sha256 only (--generation-sha256 omitted) ===
  exit=1
  Downloading the ZeroDeck installer v0.1.7...
  Verifying the installer SHA-256...
  Verifying the signed local install manifest...
  Checking the signed local install plan...
  zerodeck-install: Downloaded or installed content failed integrity verification. (integrity, INTEGRITY_MISMATCH)
    detail: SHA-256 digest mismatch for manual archive
    next: Do not use the modified files; rerun install or run `zerodeck repair --check`.
  W4-P1-12 REPRODUCED (case 1): install.sh accepted mismatched explicit --sha256/--generation-sha256 against signed manifest
  W4-P1-12 REPRODUCED (case 2): install.sh silently overwrote mismatched explicit --sha256 instead of rejecting (exit=1)
  EXIT=1
  ```

---

## Riscos que a revisão não viu

1. **Execução de código como `root` via `HOME` (`user-site`/`usercustomize.py`) mesmo após `validate_root_plugin_trust` aprovar o plugin** (`apps/daemon/worker.blood:1468`): `spawn_plugin_worker` passa `HOME=cfg.user_home` (ex.: `/home/deck`, gravável pelo usuário sem privilégio) sem `-I`/`-s` ou `PYTHONNOUSERSITE=1` mesmo para plugins `root_flag: true`. Provado ao vivo com `euid=0`.
2. **Fallback relativo em `resolve_python_host_dir`** (`apps/daemon/config.blood:103,112`): se `/opt/zerodeck/python` não existir, o daemon retorna `"hosts/python"` (caminho relativo), resolvido contra o `WorkingDirectory` potencialmente gravável pelo usuário.
3. **Probe aceita `python_host_dir` de usuário comum e gravável por todos (`0777`) rodando como `root`** (`apps/daemon/worker.blood:458-517`): não há chamada a `validate_root_plugin_trust` sobre `python_host_dir` antes de executar `import zerodeck_py_host`. Provado ao vivo (`euid=0 cwd=/workspace, probe=ready`).
4. **Sobrescrita silenciosa de hash parcial em `deploy/update/install.sh:252-258`**: passar `--sha256 <errado>` sem `--generation-sha256` faz o script ignorar o valor explícito e substituí-lo pelo digest do manifesto; além disso, `EXPECTED_VERSION` e `EXPECTED_BUILD_ID` nunca são validados contra o manifesto (nem preenchidos a partir dele) antes de invocar `host`.
5. **Ausência de `expected_generation` em `HostCli` e corrida no fluxo `--pr`** (`apps/installer/online.blood:1600-1648`): diferente de `origin/main` (`zerodeck-install.rs:1174`), o instalador online Blood não passa `expected_generation` ao `run_host`, e no modo `--pr` encadeia instalação baseline → `online_read_trust` → `zerodeckctl switch pr` sem nenhum lock entre as etapas.
6. **`should_elevate` bloqueia até mesmo `--check` para usuário sem privilégio quando `root` já existe** (`apps/installer/main.blood:148-153`): comprovado nos cenários `(A2)` vs `(A3)` de P0-01.
7. **`install.sh` baixa o helper remoto mesmo em `LOCAL_MODE=1`** (`deploy/update/install.sh:215-225`), exigindo acesso a `TARGETS_URL` mesmo quando os arquivos locais e o manifesto já estão presentes.
8. **`spawn_native_worker` herda `HOME=cfg.user_home` e fixa `req.cwd(plugin.dir)`** (`apps/daemon/worker.blood:1286,1295`): sem risco de `sys.path` do Python, mas relevantes se um plugin nativo carregar configuração/plugins auxiliares relativos a `HOME`/`cwd`.
9. **3 timeouts no baseline (`blood test --engine native`)**: `controller.backup and restore roundtrip over 10000 entries`, `controller.backup and restore stream a file larger than 64 MiB with bounded memory` e `installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file` expiraram em 30 000 ms durante a execução completa em Docker.

---

## Arquivos adicionados nesta validação

- [notes/validation-w4-security-dist.md](file:///root/orca/workspaces/zerodeck/zd-w4-sec/notes/validation-w4-security-dist.md)
- [apps/installer/security_w4_tests.blood](file:///root/orca/workspaces/zerodeck/zd-w4-sec/apps/installer/security_w4_tests.blood)
- [apps/daemon/security_w4_tests.blood](file:///root/orca/workspaces/zerodeck/zd-w4-sec/apps/daemon/security_w4_tests.blood)
- [deploy/update/tests/security_w4_preview_artifact.sh](file:///root/orca/workspaces/zerodeck/zd-w4-sec/deploy/update/tests/security_w4_preview_artifact.sh)
- [deploy/update/tests/security_w4_p0_02_cwd_probe.sh](file:///root/orca/workspaces/zerodeck/zd-w4-sec/deploy/update/tests/security_w4_p0_02_cwd_probe.sh)
- [deploy/update/tests/security_w4_install_manifest_binding.sh](file:///root/orca/workspaces/zerodeck/zd-w4-sec/deploy/update/tests/security_w4_install_manifest_binding.sh)
