# Validação independente — wave 3, segurança e integridade (W3-1.1, W3-1.2, W3-2.10)

- **Base analisada:** `refactor/zerodeck-blood` @ `45aee7e` (branch de trabalho `ygorsimoes/zd-w3-sec`)
- **Referência Rust:** `origin/main` (consultado via `git show`, sem checkout)
- **Ambiente de execução:** Docker `zerodeck-blood-dev:0.0.22-verify` (`--user 0:0`, `uid=0(root)`, `BLOOD_OFFLINE=1 blood test --engine native`)
- **Escopo:** apenas validação (nenhum arquivo de produção modificado).

## Resumo dos vereditos

| Achado | Veredito | Severidade real | Regressão vs `origin/main`? |
| --- | --- | --- | --- |
| **W3-1.1** (plugin `root` sem preflight) | **CONFIRMADO** | **P0** | Sim — regressão direta contra `supervisor.rs:895-955` |
| **W3-1.2** (TOCTOU no instalador privilegiado) | **CONFIRMADO** | **P0** | Sim — regressão direta contra `host.rs:133-141,1176-1226` |
| **W3-2.10** (TOCTOU no SHA-256 de plugin) | **CONFIRMADO** | **P1** (local) / dívida herdada (remoto) | Sim para `LocalZip` (`installer.rs:1337-1345`); `RemoteZip` também reabria `temp_path` no Rust (`installer.rs:1303-1320`) |

---

## Arquivos de teste criados

1. `apps/daemon/security_w3_tests.blood`
   - `daemon.W3-1.1 root plugin spawn must refuse non-root-owned writable tree and py_modules` (FALHA reproduzindo o defeito)
   - `daemon.W3-1.1 spawn_plugin_worker must refuse root_flag combined with has_native_backend` (FALHA reproduzindo a ausência de `check_preflight` em `spawn_plugin_worker`)
   - `daemon.W3-1.1 pure preflight and ownership checks exist and refuse unsafe root plugin trees` (PASS — controle positivo provando que as políticas puras existem e não são chamadas)
   - `daemon.W3-2.10 install_plugin_managed must not install swapped archive after sha256 verification` (FALHA reproduzindo TOCTOU real em corrida)
2. `apps/installer/security_w3_tests.blood`
   - `installer.W3-1.2 run_host must verify sha256 before extracting untrusted manual archive` (FALHA determinística provando que `extract_archive` roda antes da checagem de SHA-256)
   - `installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file` (FALHA reproduzindo TOCTOU real em corrida)

Nenhum `package.blood` precisou ser alterado; o Blood descobriu automaticamente ambos os arquivos `*_tests.blood`.

---

## W3-1.1 — Plugin com flag `root` sem preflight de ownership, permissões, ancestrais e imports

- **Veredito:** **CONFIRMADO** (P0 — regressão real vs `origin/main`).
- **Localização no HEAD (`45aee7e`):**
  - `apps/daemon/worker.blood:595-745` (`spawn_plugin_worker`), em especial o bloco de privilégio em `apps/daemon/worker.blood:639-665`.
  - Linha `647`: `if is_root && !plugin.root_flag { ... req.drop_privs(...) }`. Quando `is_root && plugin.root_flag`, o worker é spawned com `euid=0` sem nenhuma validação de ownership/modo/ancestrais/imports.
  - Linha `625`: `req.env("PYTHONPATH", cfg.python_host_dir)` sem validação de ownership/ancestrais do `PYTHONPATH`.
  - `apps/daemon/main.blood:531` e `apps/daemon/plugin_reconcile.blood:95` chamam `spawn_plugin_worker` diretamente sem chamar `plugins.check_preflight`, `storage.check_root_only_tree`, `storage.check_secure_ancestors` ou `storage.lstat_owner`.
  - `hosts/python/zerodeck_py_host/runner.py:52-58` insere `DECKY_PLUGIN_DIR/py_modules` em `sys.path[0]`, permitindo que qualquer módulo plantado em uma árvore gravável por usuário comum seja importado como `root`.
  - **Nota positiva existente:** `packages/platform/storage/safe_open.blood:76` (`storage.lstat_owner` via `zc_storage_lstat_owner`) já expõe `st_uid`/`st_gid` reais do `lstat`, e as funções puras `plugins.check_preflight` (`packages/runtime/plugins/lifecycle.blood:529-557`), `plugins.validate_root_launch` (`packages/runtime/plugins/policy.blood:183-195`), `storage.check_root_only_tree` e `storage.check_secure_ancestors` (`packages/platform/storage/ownership.blood:231-362`) já existem — falta apenas o encanamento no daemon.
- **Comparação com `origin/main` (Rust):**
  - `crates/zerodeck-plugin-host/src/supervisor.rs:895-955` (`validate_worker_launch`, chamada antes do spawn em `supervisor.rs:768-774`) recusava:
    1. `root` + `backend` (`NativeRootPlugin`, linhas `902-904`);
    2. plugin `root` com daemon não-root (`RootPluginRequiresPrivileges`, linhas `909-913`);
    3. quando `euid == 0`, executava `check_secure_ancestors(&entrypoint)`, `check_root_only_tree(&directory)`, `check_root_only_tree(parent)` e `check_secure_ancestors` + `check_root_only_tree` para cada entrada de `PYTHONPATH` (linhas `926-943`), a menos que `--allow-unsafe-root-plugins` estivesse explicitamente habilitado.
- **Correções factuais ao texto do achado:**
  - `apps/daemon/worker.blood:218-221` (`discover_single_plugin_with_manifest`) **recusa** `root` + `backend` no caminho de descoberta de manifesto, mas `spawn_plugin_worker` não revalida isso (se um chamador construir `DiscoveredPlugin` diretamente, o spawn passa).
  - Não existe flag/config `--allow-unsafe-root-plugins` em `apps/daemon/config.blood` (diferente do Rust em `crates/zerodeckd/src/main.rs:73,767-769,829`).
  - `apps/daemon/plugin_runtime.blood:840` e `1088` **chamam** `plugins.check_privileged_admin` para `install_plugin_managed` e `uninstall_plugin_managed`, falhando fechado quando `euid` é `.None` — o gap é especificamente no caminho de spawn (`spawn_plugin_worker` / `main.blood` / `plugin_reconcile.blood`).
- **Testes existentes:** nenhum teste existente afirma o comportamento defeituoso (todos os testes de `spawn_plugin_worker` em `apps/daemon/daemon_tests.blood:117` e `apps/daemon/vertical_slice_tests.blood:598,733,1432` usam `root_flag: false`).
- **Evidência real (Docker):**
  ```text
  daemon.W3-1.1 pure preflight and ownership checks exist and refuse unsafe root plugin trees (depth 0, Direct) native
    pass cases=1
  daemon.W3-1.1 root plugin spawn must refuse non-root-owned writable tree and py_modules (depth 0, Direct) native
    fail cases=1: blood failure: assert failed in daemon:daemon.W3-1.1 root plugin spawn must refuse non-root-owned writable tree and py_modules#0d2e7960faf7 (apps/daemon/security_w3_tests.blood:163)
  W3-1.1 REPRODUCED: root plugin spawned from uid=65534 mode=0777/0666 tree; probe={"euid":0,"dep":"UNTRUSTED_PY_MODULE"}
  daemon.W3-1.1 spawn_plugin_worker must refuse root_flag combined with has_native_backend (depth 0, Direct) native
    fail cases=1: blood failure: assert failed in daemon:daemon.W3-1.1 spawn_plugin_worker must refuse root_flag combined with has_native_backend#e2cdfd0ed75b (apps/daemon/security_w3_tests.blood:210)
  W3-1.1 REPRODUCED: spawn_plugin_worker did not call check_preflight and spawned root_flag+has_native_backend; probe=0
  ```

---

## W3-1.2 — TOCTOU no instalador privilegiado (`zerodeck-install host`)

- **Veredito:** **CONFIRMADO** (P0 — regressão real vs `origin/main`).
- **Localização no HEAD (`45aee7e`):**
  - `apps/installer/host_install.blood:104-120`: chama `sha256_file(cli.package)` (`104`) e `sha256_file(cli.generation)` (`108`), depois chama `inspect_manual(work, cli.package)` (`113`) e `inspect_managed(work, cli.generation)` (`117`) usando os **mesmos caminhos**.
  - `apps/installer/host_archive.blood:36-61`: `extract_archive` faz `lstat_optional(archive)` e depois reabre `archive` pelo caminho via `archives.TarReader.open(archive.clone())` (linha `51`).
  - `apps/installer/host_install.blood:197-202`: a comparação `host.sha256_matches_ci` contra `cli.sha256` / `cli.generation_sha256` só acontece **depois** de ambos os arquivos terem sido extraídos, inspecionados (`read_release_identity`, `disk_state`, `capture_service`) e lidos do disco.
  - `apps/installer/host_archive.blood:212-219`: `sha256_file` usa `host_fs.read_regular_bounded(path, MAX_ARCHIVE_SCAN_BYTES, true)` (`packages/lifecycle/host_fs/fs_ops.blood:328-361`), carregando o arquivo inteiro (até 1 GiB) em memória RAM em uma abertura separada.
- **Comparação com `origin/main` (Rust):**
  - `crates/zerodeck-updater/src/host.rs:133-141` chamava `copy_verified` (`host.rs:1176-1226`), que abria o arquivo de origem **uma única vez** com `O_NOFOLLOW`, copiava para um arquivo privado `0600` (`create_new(true)`) dentro de `WorkDir` (`0700`), calculava o SHA-256 no mesmo descriptor durante a cópia, executava `sync_all()` e verificava `actual != expected` **antes** de qualquer extração.
  - (Detalhe menor no Rust: `archive_payload_bytes` em `host.rs:1431-1471` ainda abria o caminho original previamente apenas para estimar espaço livre em disco.)
- **Correções factuais ao texto do achado:**
  - `apps/installer/host_install.blood:104-120` não apenas reabre os caminhos após o hash: **também não valida o SHA-256 esperado antes da extração** (a validação está nas linhas `197-202`).
  - `TarReader.open` usa `O_NOFOLLOW`, o que bloqueia troca por symlink no último componente, mas **não** impede substituição atômica (`rename`) de arquivo regular nem modificação in-place entre `sha256_file` e `TarReader.open`.
- **Testes existentes:** nenhum teste existente afirma o comportamento defeituoso.
- **Evidência real (Docker):**
  ```text
  installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file (depth 0, Direct) native
    fail cases=1: blood failure: assert failed in installer:installer.W3-1.2 run_host must not extract swapped managed archive after sha256_file#e107fc1405a5 (apps/installer/security_w3_tests.blood:132)
  W3-1.2 REPRODUCED: run_host accepted generation_sha256=a98417ddda7d225222044b5f44eecbe2722fbb7218d999ee56f06517527d622a and installed EVIL_DAEMON_SWAPPED on attempt 2

  installer.W3-1.2 run_host must verify sha256 before extracting untrusted manual archive (depth 0, Direct) native
    fail cases=1: blood failure: assert failed in installer:installer.W3-1.2 run_host must verify sha256 before extracting untrusted manual archive#58aaf822bf52 (apps/installer/security_w3_tests.blood:57)
  W3-1.2 REPRODUCED: run_host extracted corrupt archive before checking sha256; got stage=filesystem code=FILESYSTEM_IO detail=invalid source `/var/tmp/.zc-w3-12-order.blood-tmp-30-14521291318601870342/corrupt-manual.tar`: unsafe or malformed archive entry
  ```

---

## W3-2.10 — TOCTOU no SHA-256 de instalação de plugin

- **Veredito:** **CONFIRMADO** (P1 para instalação local — regressão real vs `origin/main`).
- **Localização no HEAD (`45aee7e`):**
  - `apps/daemon/plugin_runtime.blood:333-354`: `sha256_file_hex` faz `lstat(path)`, abre `path` com `.ReadNonBlockNoFollow`, calcula `hash_fd(fd, st.len)` e fecha `fd`.
  - `apps/daemon/plugin_runtime.blood:485-516`: `extract_archive_to` faz outro `lstat(path)`, reabre `path` com `.ReadNonBlockNoFollow` e passa o novo `fd` para `extract_zip_archive` (`ZipReader.from_fd`) ou `extract_tar_archive` (`TarReader.from_fd`).
  - `apps/daemon/plugin_runtime.blood:729` (remoto), `762` (local) e `793` (`extract_archive_to`) são os pontos de chamada em `install_plugin_managed`.
  - `packages/platform/archives/zip_reader.blood:152` (`ZipReader.from_fd`) e `packages/platform/archives/tar_reader.blood:685` (`TarReader.from_fd`) **já aceitam** um `std.os.Fd` aberto — portanto, manter o mesmo descriptor (ou copiar uma vez para um arquivo privado `0600` e reabrir/manter o `fd`) não exige mudanças em `packages/platform/archives`.
- **Comparação com `origin/main` (Rust):**
  - Para **`LocalZip`**, `crates/zerodeck-core/src/installer.rs:1337-1345` chamava `open_and_hash_local_file` (`installer.rs:1375-1418`), que fazia hash e `seek(0)` no **mesmo `File` handle** encapsulado em `VerifiedArchive` (`installer.rs:1350-1354`) e o entregava diretamente a `extract_into_staging_from_file`. Logo, o código Blood é uma **regressão real**.
  - Para **`RemoteZip`**, `crates/zerodeck-core/src/installer.rs:1303-1320` também escrevia em `.download-<uuid>.zip` e depois reabria `File::open(&temp_path)` — portanto esse subcaminho já tinha reabertura no Rust (embora Blood crie o temp com `0o600` via `write_durable_mode`, enquanto o Rust usava `tokio::fs::File::create` com umask).
- **Correções factuais ao texto do achado:**
  - `extract_archive_to` vai de `apps/daemon/plugin_runtime.blood:485` a `516` (não `515`).
  - Para o fluxo local, `install_plugin_managed` faz **três** acessos por caminho: `lstat` em `748`, `sha256_file_hex` (`lstat` + `open` + `close`) em `762`, e `extract_archive_to` (`lstat` + `open`) em `793`.
- **Testes existentes:** nenhum teste existente afirma o comportamento defeituoso.
- **Evidência real (Docker):**
  ```text
  daemon.W3-2.10 install_plugin_managed must not install swapped archive after sha256 verification (depth 0, Direct) native
    fail cases=1: blood failure: assert failed in daemon:daemon.W3-2.10 install_plugin_managed must not install swapped archive after sha256 verification#575d41191529 (apps/daemon/security_w3_tests.blood:339)
  W3-2.10 REPRODUCED: install_plugin_managed accepted sha256=97e138294a6264cfc5cfcf142afadaf807b98dabbbf718f3c533c46cc2cadc85 and extracted EVIL_PAYLOAD_SWAPPED on attempt 35
  ```

---

## Riscos que a revisão não viu

1. **Validação de SHA-256 tardia no instalador (`apps/installer/host_install.blood:104-120` vs `197-202`):** mesmo sem corrida TOCTOU, ambos os archives não verificados são integralmente extraídos para `work` e inspecionados (incluindo parsing de `release.json` e `disk_state`/`capture_service`) antes de `host.sha256_matches_ci` ser chamado. Um archive corrompido ou malicioso com hash errado alcança o parser TAR/gzip e o extrator.
2. **Alocação em RAM de até 1 GiB por archive no instalador (`apps/installer/host_archive.blood:212-219`):** `sha256_file` chama `host_fs.read_regular_bounded(path, MAX_ARCHIVE_SCAN_BYTES, true)`, que lê o arquivo inteiro em memória em vez de fazer streaming em chunks de 64 KiB.
3. **Flags de segurança zeradas em `archive_fact` (`apps/installer/host_archive.blood:312-329`):** `is_symlink: false`, `has_unsafe_entry: false` e `has_duplicate_entry: false` são fixados em código. Embora `TarReader` recuse entradas duplicadas e modos graváveis por padrão (`tar_reader.blood:619-623`), `host.validate_archive` nunca recebe sinais reais do scanner.
4. **Terceiro `lstat` por archive em `inspect_manual` / `inspect_managed` (`apps/installer/host_archive.blood:262,293`):** o tamanho `archive_bytes` é obtido de uma terceira chamada `lstat_optional(archive)` independente tanto do hash quanto da extração.
5. **Reabertura e `lstat` vs `fstat` em `sha256_file_hex` (`apps/daemon/plugin_runtime.blood:333-354`):** `sha256_file_hex` calcula `st.len` via `lstat(path)` e passa esse tamanho para `hash_fd(fd, st.len)` sem chamar `stat_fd(fd)` no descriptor aberto nem checar identidade inode/device. Se o arquivo crescer ou for trocado entre `lstat` e `open`, o hash lê apenas os primeiros `st.len` bytes antigos (ou bytes de outro arquivo).
6. **Mesmo `lstat` → `read_regular_bounded_nofollow` em `host_fs.read_regular_bounded` (`packages/lifecycle/host_fs/fs_ops.blood:328-361`):** valida `lstat` e depois chama `read_regular_bounded_nofollow` em uma segunda syscall pelo caminho.
7. **Ausência de recusa de plugin `root` quando o daemon é não-root (`apps/daemon/worker.blood:647`):** diferente do Rust (`supervisor.rs:909-913`), `spawn_plugin_worker` não retorna erro quando `!is_root && plugin.root_flag`; o plugin sobe silenciosamente sem privilégios.
8. **Ausência de checagem de ancestrais de `--managed-generation` no daemon (`apps/daemon/config.blood` / `apps/daemon/main.blood`):** no Rust, `crates/zerodeckd/src/install.rs:89` chamava `zerodeck_platform::ensure_root_owned_ancestors(&canonical_root)` ao resolver uma geração gerenciada; no porte Blood não há chamada equivalente a `ensure_root_owned_ancestors` em `apps/daemon/`.
9. **Download remoto gravado sem copiar/reter o mesmo `fd` (`apps/daemon/plugin_runtime.blood:720-733`):** o conteúdo baixado em memória (`content`) é gravado em `.download-<uuid>.zip` (`0o600`), depois reaberto por caminho para hash (`729`) e reaberto novamente por caminho para extração (`793`).
10. **Modos Unix graváveis em ZIP de plugin não são rejeitados (`apps/daemon/plugin_runtime.blood:356-360,404`):** diferente do caminho TAR (que chama `plugins.validate_safe_install_mode` em `446`), `extract_zip_archive` normaliza silenciosamente `entry.unix_mode` para `0o755`/`0o644` sem recusar entradas `0o777`/`0o666` no archive. (Baixa severidade na extração porque `write_extracted_file` reescreve o modo seguro, mas é assimetria de política entre ZIP e TAR.)
11. **`spawn_plugin_worker` não revalida `root_flag && has_native_backend` (`apps/daemon/worker.blood:595-665`):** embora `discover_single_plugin_with_manifest` (`218-221`) recuse essa combinação em manifestos lidos do disco, `spawn_plugin_worker` aceita um `DiscoveredPlugin` com ambos `true` porque não chama `plugins.check_preflight` nem `plugins.validate_root_launch`.
