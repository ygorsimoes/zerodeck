# ZeroDeck · Blood — deep review final (PR #127, head de fechamento)

- **Head auditado:** `04c0fcd` (`ci(blood): green CI — native lane, docs links, lifecycle recipe, infra lint`)
- **Branch:** `ygorsimoes/zd-deep` (base `refactor/zerodeck-blood`)
- **Referência Rust:** `/root/zd-analysis/zerodeck` (`crates/`)
- **Escopo:** revisão independente e hostil de todo o PR (42 pacotes no grafo, 7 apps, 4 shims C, 76 `*_tests.blood`, CI, docs e contratos congelados). Nenhum arquivo de código, teste, CI ou doc foi alterado.

## Veredito

**NO-GO (para merge como substituto direto em produção do `main` Rust).**

A migração arquitetural e a verificação estática/nativa estão em excelente estado — `blood check` verde, **652/652** testes nativos passando (`failed=0 skipped=0 refused=0`), grafo/versão/licenças ok, os 44 arquivos TS gerados são **idênticos byte a byte** aos da referência Rust e a grande maioria dos 35 achados da wave 2 está realmente fechada (incluindo libsodium em `trust_crypto`, OpenSSL 3 em `tls_native`, `drop_privs`, jail ancorado na raiz de plugins/dados, `/fetch` em streaming, `parse_ws_inbound` via `contracts.wire`, `ops_activate_generation` com journal e `/readyz`, `op_reset_cef` in-process, IDs de job `rust`/`deny` e política de licenças).

Entretanto, restam **3 blockers** de produção: (1) HTTPS de saída segue bloqueado em `apps/controller/network.blood` e `apps/release/http_api.blood`, e **não existe resolvedor DNS real** (`getaddrinfo`) em lugar nenhum do repositório; (2) `is_forbidden_path` pula a proteção de `state/trust.json` sempre que qualquer segmento anterior do caminho se chama `data` ou `settings`; (3) 6 jobs de release/preview/channel/qualification seguem desligados com `if: false` (`TODO(#17)`), `release-pipeline.yml:prepare` não está gated e chama subcomando não portado, o instalador online segue rejeitado (embora o `README.md` o anuncie como fluxo principal) e o daemon mantém `cef_available = false`, `admin_available = false` e gerenciamento de plugins não inicializado.

## Contagem por severidade

| Severidade | Quantidade |
|---|---:|
| **blocker** | 3 |
| **high** | 5 |
| **medium** | 9 |
| **low** | 6 |
| **Total** | **23** |

## As 5 prioridades

1. **HTTPS de saída e DNS real (`getaddrinfo`)** — remover os bloqueios `TODO(tls_native)` em `apps/controller/network.blood` e `apps/release/http_api.blood` e implementar um `HostResolver` de sistema (mantendo o pin de IP de `network_policy` antes de discar) no lugar de `LiteralResolver`/`StaticResolver` no daemon (`/fetch`), controller e release.
2. **Corrigir escopo de `is_forbidden_path` para `state/trust.json`** — validar igualdade contra `<canonical_root>/state/trust.json` em vez de procurar `"data"`/`"settings"` em qualquer segmento do prefixo, eliminando o bypass quando o update root vive sob `data/` ou `settings/`.
3. **Fechar lacunas de entrega (CI gated, `install.sh` online e subsistemas do daemon)** — decidir entre portar `apps/release` + `install.sh` online + CEF/admin/plugin-manager do daemon antes de sair de draft, ou atualizar explicitamente README/contratos e gatear `release-pipeline.yml:prepare` para não anunciar nem disparar caminhos não suportados.
4. **Endurecer fronteiras de arquivo/processo remanescentes** — corrigir `apply_dir_mode` com `O_NOFOLLOW` em `apps/recover`, substituir o `FREE_SPACE_FACT_BYTES` fixo de 1 TiB por `statvfs` real em `host_install`, ler `plugin.json` via `SafePath` com limite de tamanho, suportar paths > 100 bytes em `ops_tar_header` e matar o grupo de processo (`-pid`) em `zc_wait_kill_timeout`.
5. **Corrigir drift de docs, `check-graph.sh` e performance de restore** — fechar os 4 furos de validação em `tools/check-graph.sh`, eliminar o `O(N²)`/`modes.clone()` recursivo na restauração de árvores com modos, usar relógio monotônico em deadlines de readiness/activation e alinhar `CONTRIBUTING.md`, `AGENTS.md` e `docs/migration/blood-idioms.md`.

## Achados

| # | Severidade | arquivo:linha | Achado | Por que | Correção sugerida |
|---|---|---|---|---|---|
| 1 | blocker | `apps/controller/network.blood:211,223`; `apps/controller/main.blood:833`; `apps/release/http_api.blood:190,224`; `packages/runtime/gateway_fetch/resolver.blood:29-58`; `packages/runtime/gateway_http/server.blood:217,225` | `net_url_policy` ainda rejeita todo `https://` com `TODO(tls_native): outbound HTTPS is not yet implemented` (e `network_tests.blood:696` testa essa string); `apps/release/http_api.blood:190` faz o mesmo. Além disso, **não existe resolvedor DNS real** no repo: `resolver.blood` expõe apenas `LiteralResolver` e `StaticResolver`, injetados no controller (`LiteralResolver`), no `/fetch` do daemon (`LiteralResolver` quando `fetch_resolver_entries` está vazio) e em `apps/release` (`StaticResolver([localhost])`). | Mesmo com `tls_native` (OpenSSL 3) pronto e ligado em `gateway_fetch`, `zerodeckctl update` contra GitHub, `preview install --pr N`, `/fetch` de plugins para hostnames DNS e chamadas GitHub API de `zerodeck-release` falham em produção. | Implementar um `HostResolver` baseado em `getaddrinfo` (atrás da fronteira de plataforma/FFI ou stdlib) mantendo `validate_and_pin` por hop; remover o bloqueio `.Https` em `controller/network.blood` e `release/http_api.blood`; atualizar `network_tests.blood` com fixture TLS real (cert + hostname + pin de IP). |
| 2 | blocker | `packages/lifecycle/recover_reader/recover_reader.blood:116-132`; `packages/lifecycle/host/path_and_hash.blood:288` | `is_forbidden_path(path)` retorna `false` sempre que qualquer segmento do `prefix` antes de `/state/trust.json` for `"data"` ou `"settings"`. | Se o update root residir sob um diretório contendo `data` ou `settings` (ex.: `/home/deck/data/zerodeck/state/trust.json`), journal/backup/recovery **permite sobrescrever `state/trust.json`**, violando monotonicidade de confiança (AGENTS §4). Inversamente, arquivos de plugin em outras subárvores (ex.: `logs/state/trust.json`) são falsamente rejeitados. | Passar `canonical_root` explicitamente e verificar `canonical(path) == canonical_root + "/state/trust.json"` (mantendo rejeição relativa exata `"state/trust.json"`), adicionando testes para root sob `data/`/`settings/`. |
| 3 | blocker | `.github/workflows/preview.yml:51`; `.github/workflows/qualify-release.yml:95`; `.github/workflows/release.yml:47`; `.github/workflows/release-pipeline.yml:42,155,505`; `.github/workflows/channels.yml:50`; `apps/installer/main.blood:450`; `deploy/update/install.sh:153`; `apps/daemon/dispatch.blood:193-194`; `apps/daemon/ws_routes.blood:222,234,313,347` | Seis jobs de release/preview/channels/qualification estão desligados com `if: false` (`TODO(#17)`), e `release-pipeline.yml:prepare` não está gated mas invoca `just release candidate --verify` (ainda `TODO(13b)`). `apps/installer/main.blood:450` e `deploy/update/install.sh:153` rejeitam instalação online (`curl ... | bash`). No daemon vivo (`apps/daemon/main.blood`), `cef_available` e `admin_available` ficam sempre `false`, e `loader/install_plugin`, `utilities/install_plugin` e `loader/uninstall_plugin` retornam `BackendError: plugin manager is not initialized`. | O PR não entrega paridade operacional completa com a referência Rust para instalação online, trem de release automatizado, administração QAM, supervisor CEF e install/uninstall de plugins via WS. | Antes de sair de draft, concluir os portes pendentes ou documentar explicitamente o escopo parcial (alinhando `README.md`, `CHANGELOG.md` e `release-pipeline.yml:prepare` com gate `if: false`). |
| 4 | high | `apps/recover/recover.blood:192-200,315-328` | `apply_dir_mode` chama `std.sys.Fs.open_mode_os(path, .Read, safe_mode)` (sem `O_NOFOLLOW`) e `create_dir_mode` o chama incondicionalmente mesmo quando `create_dir_mode_os` retorna `.Exists`. | Se um caminho de diretório alvo for substituído por symlink durante a recuperação, `zerodeck-recover` executa `set_file_mode` através do symlink (chmod arbitrário em diretório/arquivo alvo do link). | Usar abertura `O_NOFOLLOW | O_DIRECTORY` (ou verificar `lstat` antes e falhar fechado se symlink) antes de `set_file_mode`, e adicionar teste com symlink pré-existente no destino. |
| 5 | high | `apps/installer/host_install.blood:31,134-140` | `FREE_SPACE_FACT_BYTES` está fixado em `1 TiB` (`1024^4`) em vez de medir espaço livre real no filesystem. | `validate_host_install` nunca bloqueia uma instalação sem espaço em disco no Steam Deck, podendo falhar no meio da extração/aplicação. | Expor `statvfs` na fronteira de plataforma (ou reutilizar syscall da stdlib se disponível) e passar `f_bavail * f_frsize` real para `work` e `root`. |
| 6 | high | `apps/daemon/assets.blood:135-145,165-190`; `apps/daemon/worker.blood:86` | `read_manifest_name` e `parse_plugin_json` leem `${plugin_dir}/plugin.json` com `std.sys.Fs.read_text` direto, fora de `SafePath`, sem `O_NOFOLLOW` nem limite de bytes. Além disso, `find_plugin_dir` lista e lê o `plugin.json` de **todos** os plugins a cada requisição HTTP de asset. | Um plugin não privilegiado pode trocar `plugin.json` por symlink para arquivo grande/especial (ex.: `/dev/zero`), travando ou causando OOM no daemon, e rotas públicas de assets sofrem amplificação de I/O por requisição. | Ler `plugin.json` via `SafePath` (ou `open` com `.ReadNonBlockNoFollow` + limite de ex. 64 KiB) e cachear o mapa `nome -> dir` por revisão de inventário em vez de reler o diretório a cada request. |
| 7 | high | `tools/check-graph.sh:539-551,605-609,623-625,825` | Quatro brechas no gate estático: (a) `continue` na linha 625 pula a checagem de `dep_caps` para `test_deps` externos `test_only`; (b) a checagem de `ffi` só verifica que `symbols` não está vazio, sem conferir se cada símbolo `extern` em `.blood` está declarado em `ffi.symbols` nem se há `.c` extras em disco; (c) `test_caps` só é validado contra `KNOWN_CAPS`, sem teto; (d) `workspace.blood` (seus `Grant { via: [...] }`) não é auditado. | Regressões futuras de FFI/caps em testes, símbolos C não declarados ou grants inesperados em `workspace.blood` passam silenciosamente por `check-graph.sh`. | Validar `dep_caps` e `KNOWN_CAPS` também em `test_only`, cruzar `extern` `.blood` vs `ffi.symbols` e listar `.c` em disco, definir política de `test_caps` e auditar `workspace.blood`. |
| 8 | high | `apps/controller/operations_backup.blood:54` | `ops_tar_header` rejeita qualquer entrada com nome > 100 bytes (`name.len() > 100u64`), sem suporte a prefixo USTAR nem bloco estendido PAX/GNU `L`. | Backups de dados reais de plugins com caminhos aninhados (ex.: `data/<plugin>/<subdir>/<arquivo>` > 100 bytes) falham mesmo estando dentro do orçamento de tamanho e contagem. | Implementar prefixo USTAR (até 255 bytes) ou cabeçalho PAX `path=` no escritor de backup (que o `tar_reader.blood` já lê). |
| 9 | medium | `packages/platform/processes/spawn.c:371-410` | `zc_wait_kill_timeout` envia `sig` e `SIGKILL` somente para `pid`, não para o grupo de processo `-pid` criado por `new_pgroup = 1`. | Subprocessos filhos spawnados por um worker de plugin que ignorem fechamento do socketpair sobrevivem ao `PluginWorker.stop()`. | Enviar sinal ao grupo (`kill(-pid, sig)` / `kill(-pid, SIGKILL)`) quando `new_pgroup` estiver ativo (mantendo reap do `pid` e tratando `ESRCH`). |
| 10 | medium | `packages/platform/processes/spawn.c:149,266` | `zc_spawn` passa `req.path` diretamente para `execve` sem validar terminação NUL (ao contrário de `zc_exec:422`). Hoje `spawn.blood:219` acrescenta `\0`, mas o shim C não se defende sozinho. | Se um chamador futuro omitir o `\0` em `path`, há leitura fora dos limites no filho após `fork`. | Copiar/validar `path[path_len - 1] == 0` em `zc_spawn` antes de `fork`, igual a `zc_exec`. |
| 11 | medium | `packages/platform/tls_native/tls_native.c:340,515,693` | `zc_tls_connect_fd` salva `conn->orig_flags` após ativar `O_NONBLOCK`, mas restaura os flags apenas nos caminhos de erro; `zc_tls_close`/`free_conn` nunca restaura `orig_flags`. | Após fechar a stream TLS, o descritor retornado ao chamador (se reutilizado antes de `close_quiet`) permanece permanentemente non-blocking. | Chamar `restore_flags(conn->fd, conn->orig_flags)` em `free_conn` (ou remover o campo morto se o contrato passar a fechar sempre). |
| 12 | medium | `apps/installer/host_readiness.blood:27,71`; `apps/controller/operations_activate.blood:75,123`; `apps/daemon/worker.blood:210-212` | Deadlines e cálculos de tempo decorrido usam `host_fs.now_ns()` (que lê `std.time.wall_ns()`, relógio de parede) em `host_readiness`/`operations_activate`. Em `worker.blood:212`, `std.sys.Clock.now() - start` não protege contra salto retrógrado se a implementação do relógio não for estritamente monotônica. | Ajuste NTP durante a janela de 60 s de readiness pode encerrar o wait cedo (rollback falso) ou esticá-lo; salto negativo em `worker.blood` pode causar trap de underflow `u64`. | Usar `std.sys.Clock.monotonic_ns` (ou fonte monotônica garantida pela stdlib) com subtração saturada para todos os deadlines e timeouts. |
| 13 | medium | `packages/lifecycle/host_fs/journal_io.blood:304-326`; `apps/recover/recover.blood:495-533` | `restore_tree_with_modes` e `copy_tree_durable` fazem busca linear `lookup_saved_mode` em `Vec<SavedEntryMode>` para cada entrada **e** executam `modes.clone()` a cada nível recursivo de diretório. | Custo `O(N²)` em comparações de string e `O(profundidade × N)` clones de memória ao restaurar árvores grandes de dados de plugins. | Indexar os modos em `std.Map<str, u32>` e passar por empréstimo (sem `.clone()` por diretório). |
| 14 | medium | `packages/lifecycle/host_fs/journal_io.blood:253-286` | `read_tree_modes` faz `continue` silencioso quando uma entrada do `.modes` tem `path`/`mode` ausente ou de tipo inválido, e usa `get_view` (last-key-wins). | Um manifesto `.modes` corrompido cai silenciosamente para modos fallback (`0600`/`0700`) sem alertar nem falhar fechado. | Falhar fechado com `JournalInvalid` em qualquer item malformado ou chave duplicada em `.modes` (alinhado com `state_json.blood`). |
| 15 | medium | `apps/daemon/worker.blood:463-466` | `is_root` assume `false` quando `std.os.current_euid()` retorna `.None`. | Padrão fail-open: se `current_euid()` falhasse em algum ambiente, o drop de privilégio seria pulado silenciosamente. | Falhar fechado (recusar spawn de plugin não-root) se `current_euid()` retornar `.None`. |
| 16 | medium | `apps/controller/operations_restore.blood:199,224-234,284-292`; `apps/controller/operations_backup.blood:96-102` | `ops_restore_from_fd` popula `staged_roots`, `staged_settings` e `staged_data` e depois sombreia `staged_roots` na linha 284 (código morto). Além disso, `ops_backup_safe_mode(0o000, false)` transforma modo `0000` em `0644` (e `0755` para dir). | Código sombreado confunde auditoria; um arquivo intencionalmente `0000` seria alargado para legível no backup/restore. | Remover variáveis mortas e preservar `0000` (ou documentar a política explícita de normalização para arquivos sem bits). |
| 17 | medium | `apps/recover/recover.blood:71-80`; `apps/controller/operations_backup.blood:331` | `normalized_abs` em `recover.blood` aceita `//`, `/./` e `/` final (só checa prefixo `/` e ausência de `..`). Em `operations_backup.blood:331`, qualquer `IoError` de variante `.Other` (não só `ELOOP`) é reportado como `"refusing to archive the symlink"`. | Validação de caminho mais frouxa que `host.is_absolute_normalized`; mensagem de erro enganosa mascara falhas de I/O reais no backup. | Rejeitar componentes vazios internos e `.` em `normalized_abs`; checar `code == std.os.ELOOP` antes de emitir mensagem de symlink. |
| 18 | low | `deploy/update/install.sh:230-238` | Quando `START=1` e `CHECK_ONLY=0`, `install.sh` adiciona `--start` duas vezes em `host_args`. | Ruído nos logs/argumentos e fragilidade caso o parser de CLI rejeite flags repetidas no futuro. | Adicionar `--start` em um único ramo `else` quando `CHECK_ONLY=0`. |
| 19 | low | `packages/platform/storage/safe_open.c:79` | `zc_storage_umask` chama `umask()`, que é global de processo e não thread-safe. Hoje é usado apenas por `priv fn set_process_umask` em testes. | Se algum dia for chamado em paralelo ou fora de testes isolados, altera a umask de todas as threads. | Manter explicitamente restrito a testes sequenciais e documentar a restrição no comentário de `safe_open.c`. |
| 20 | low | `apps/daemon/worker.blood:210-217` | `probe_python_host_with_timeout` drena `err_fd` (até 512 bytes) somente após o processo Python encerrar (e não drena `out_fd`). | Um interpretador ou pacote corrompido que imprima > 64 KiB no import bloqueia no pipe e é reportado como `.TimedOut` em vez de `.ImportFailed`. | Drenar `out_fd`/`err_fd` em modo non-blocking durante o wait ou redirecionar `stdout` para `/dev/null` no probe. |
| 21 | low | `CONTRIBUTING.md:119-120,205`; `AGENTS.md:42`; `docs/migration/blood-idioms.md:190-191`; `README.md:53-62` | Drift residual de docs: `CONTRIBUTING.md:205` e `AGENTS.md:42` dizem `pnpm@12.16.1`, enquanto `package.json:4`, `Dockerfile:15` e `CONTRIBUTING.md:38` usam `12.29.0`; `blood-idioms.md:190-191` ainda cita `40 pacotes`, `65 *_tests.blood` e `538` testes (real: **42**, **76**, **652**); `CONTRIBUTING.md:119-120` lista `just dist v0.1.7` (gated `TODO(#17)`); `README.md:53-62` anuncia `install.sh` online via `curl | bash` (rejeitado neste build). | Contribuidores e operadores encontram pins/contagens divergentes e comandos que não funcionam no head atual. | Atualizar `pnpm@12.29.0`, as contagens `42 / 76 / 652` em `blood-idioms.md` e sinalizar claramente no `README.md`/`CONTRIBUTING.md` que o instalador online e `just dist` aguardam `apps/release`. |
| 22 | low | `packages/lifecycle/trust_crypto/trust_crypto.blood:183-195` | `parse_private_key` aceita conteúdo fora do bloco `BEGIN PRIVATE KEY` / `END PRIVATE KEY` (concatena todas as linhas que não começam com `-----`). | Aceita texto lixo antes/depois do PEM se o resultado concatenado coincidir com base64 válido de 48 bytes. | Começar a acumular somente após a linha `-----BEGIN PRIVATE KEY-----` exata e parar em `-----END PRIVATE KEY-----`, rejeitando qualquer texto não vazio fora do envelope. |
| 23 | low | Ver seção "Arquitetura / arquivos > 500 linhas" abaixo; `tools/check-graph.sh` (`ALLOWED_DEPS`) | 42 arquivos não-teste (e 16 arquivos `*_tests.blood`) excedem 500 linhas; o maior arquivo de produção é `gateway_fetch/fetch_client.blood` (1.275 linhas). Além disso, `ALLOWED_DEPS` em `tools/check-graph.sh` permite mutuamente `gateway_fetch` ↔ `gateway_http` (o DFS ainda bloqueia ciclos reais, mas a matriz permite). | Arquivos grandes dificultam revisão e manutenção; aresta bidirecional na matriz pode ocultar uma dependência circular acidental até o DFS disparar. | Fatiar os arquivos > 900 linhas por responsabilidade (ver lista abaixo) e remover a aresta desnecessária na matriz `ALLOWED_DEPS`. |

## Comparação de contratos vs. referência Rust (`/root/zd-analysis/zerodeck`)

- **44 TypeScript DTOs gerados (`frontend/src/protocol/generated/`):** `diff -rq` contra a referência Rust retornou **idêntico byte a byte** (`TS_DIFF=IDENTICAL`).
- **18 rotas HTTP (`packages/contracts/routes.blood:43-62`):** todas as 18 rotas declaradas e registradas (`register_daemon_routes`).
- **25 rotas WS (`apps/daemon/routes.blood:8-34`):** paridade exata de nomes com `crates/zerodeck-server/src/ws/dispatch.rs`. Ressalva: no daemon vivo, `zerodeck/system/*` (7 rotas) e `zerodeck/cef/*` (2 rotas) estão com flags `admin_available`/`cef_available = false`, e `loader/install_plugin`, `utilities/install_plugin`, `loader/uninstall_plugin` retornam `BackendError` (achado #3).
- **33 códigos de erro (`packages/contracts/error.blood:35-69`):** tabela ordenada completa com os códigos Rust + adições Blood documentadas (`IndeterminateCallOutcome`, `InvalidArgsJson`, `InvalidSession`, `UnexpectedMessageDirection`).
- **33 fixtures de journal (`tests/fixtures/journal/`):** incluem os casos válidos (`valid_mutating.json`, `valid_committing.json`, `valid_nested_data_trust.json`, `valid_nested_state_trust.json`), marcadores e todos os inválidos (`invalid_phase_*`, `invalid_trust_target.json`, `invalid_noncanonical_uuid.json`, `recover_missing_*`).
- **Unidades systemd (`deploy/systemd/*.service`):** todos os 5 `ExecStart` (`exec-current`, `admin apply-env`, `update --check-only`, `recover-boot`, `apply`) são aceitos e despachados por `apps/controller/main.blood`.
- **Links relativos em Markdown:** `BROKEN_LINKS=0` em todos os `.md` de raiz, `docs/` e `deploy/`.
- **Remanescentes Rust:** zero `.rs`, `Cargo.toml`, `Cargo.lock` ou `deny.toml` no repositório.

## Performance e memória

- **`/fetch` em streaming (`packages/runtime/gateway_http/server.blood:73-78,659-720`):** ligado ao daemon vivo com fila máxima de `256 KiB`, high-water mark de `128 KiB` e limite de `32` chunks por turno. Sem bufferização de 16 MiB.
- **Reserva de frame WS (`packages/runtime/ws_session/frame.blood:177-186,315-320`):** teto `MAX_INITIAL_PAYLOAD_RESERVE` impede alocação de 16 MiB apenas pelo header; `bytes_retained()` contabiliza `max(len, cap)`.
- **Cache de replay (`packages/runtime/replay/cache.blood`):** agora usa índice `completed_by_id` e fila `completed_order` com compactação (`order_head`) e expiração lazy, eliminando os clones profundos O(n) por admissão.
- **Backup/restore streaming (`apps/controller/operations_backup.blood`, `operations_restore.blood`):** streaming em chunks de `64 KiB` com scratch reutilizável e teste > 64 MiB (`operations_tests.blood:1174`).
- **Hot paths ainda subótimos:**
  - `apps/daemon/assets.blood:165-190`: `find_plugin_dir` lista `plugins/` e lê todo `plugin.json` a cada asset request (achado #6).
  - `packages/lifecycle/host_fs/journal_io.blood:304-326` e `apps/recover/recover.blood:495-533`: varredura linear + `modes.clone()` recursivo (achado #13).
  - `packages/runtime/cef_cdp/http_client.blood:237`: usa backoff em vez de busy spin.

## Arquitetura — arquivos > 500 linhas (não-teste)

| Linhas | Arquivo | Proposta de corte |
|---:|---|---|
| 1275 | `packages/runtime/gateway_fetch/fetch_client.blood` | Separar exchange HTTP/1.1, handshake TLS e loop de redirect/retry |
| 1240 | `apps/controller/status.blood` | Separar tipos/schema, leitura de estado/arquivos e renderizadores texto/JSON |
| 1134 | `apps/controller/admin_ops.blood` | Separar parsing CLI de admin, lock/store e apply/authorize |
| 1008 | `packages/terminal/render.blood` | Separar widgets/layout de cada aba (status, doctor, qam, logs, modal) |
| 997 | `apps/controller/doctor.blood` | Separar checks por domínio (systemd, plugins, steam, storage) |
| 951 | `apps/controller/main.blood` | Separar parser de flags de validação/dispatch/help |
| 937 | `apps/controller/network.blood` | Separar HTTP bounded client, validação de chaves e parser de canal |
| 859 | `tools/check-graph.sh` | Extrair matriz §5.2 para JSON/TOML ou módulo Python dedicado |
| 836 | `packages/platform/archives/tar_reader.blood` | Separar decodificação gzip, PAX/GNU metadata e leitura de entradas |
| 818 | `packages/runtime/gateway_http/server.blood` | Separar `FetchStreamQueue`/pumping do ciclo `GatewayServer` |
| 806 | `apps/recover/recover.blood` | Separar I/O atômico/modos, leitura `.modes` e fluxo `run_with_limit` |
| 798 | `apps/installer/main.blood` | Separar `run_install_local`, confirmação e formatação de erro |
| 796 | `apps/cli/completions/bash.blood` | Dados estáticos gerados (manter ou gerar de schema) |
| 756 | `apps/controller/preview_net.blood` | Separar parser/validação de descriptor/index e fetch de preview |
| 754 | `apps/installer/cli.blood` | Separar parser de `host`, `install` e `verify` |
| 744 | `packages/runtime/plugins/install.blood` | Separar validação de archive/manifest e transação de install |
| 742 | `apps/daemon/worker.blood` | Separar discovery/probe, framing IPC e supervisor `PluginWorker` |
| 741 | `packages/platform/tls_native/tls_native.c` | Aceitável como shim C único (exigência de lista fixa de shims) |
| 707 | `packages/runtime/replay/cache.blood` | Separar índices/ordem/eviction das operações públicas de admissão |
| 663 | `apps/daemon/dispatch.blood` | Separar parsing inbound, tabela de pending e handlers síncronos |
| 661 | `packages/runtime/steam/qam_mode.blood` | Separar modelo/transições de persistência/render |
| 661 | `packages/lifecycle/host_fs/fs_ops.blood` | Separar primitivas atômicas, copy streaming e ownership/boot_id |
| 658 | `packages/runtime/plugins/lifecycle.blood` | Separar estado/eventos de transição |
| 652 | `apps/controller/operations_backup.blood` | Separar escritor TAR puro da orquestração de `op_backup` |
| 632 | `packages/runtime/gateway_http/gateway.blood` | Separar handlers estáticos/plugin de health/auth |
| 630 | `apps/release/http_api.blood` | Separar DTOs GitHub do cliente HTTP |
| 625 | `apps/release/main.blood` | Separar parser CLI do dispatch |
| 616 | `packages/platform/storage/pure/domain.blood` | Separar canonicalização/enclosed de erros/tipos |
| 605 | `apps/daemon/main.blood` | Separar `process_ws_message`/poller do bootstrap `run_daemon` |
| 588 | `packages/lifecycle/host_fs/journal_io.blood` | Separar manifesto `.modes` do fluxo begin/commit/restore |
| 587 | `apps/cli/completions/zsh.blood` | Dados estáticos de completion |
| 586 | `packages/runtime/ws_session/frame.blood` | Separar encoder de header/frame do decoder incremental |
| 580 | `packages/terminal/model.blood` | Separar estado de modais/filtros |
| 577 | `packages/runtime/gateway_fetch/fetch_proxy.blood` | Separar parsing de query/auth do loop de proxy |
| 576 | `packages/lifecycle/admin/plan.blood` | Separar validação de schema de builders |
| 571 | `packages/lifecycle/activation/activation.blood` | Separar regras de transição da checagem de pré-condições |
| 569 | `packages/lifecycle/host/user_integration.blood` | Separar geração de desktop/wrapper de validação |
| 562 | `packages/platform/storage/safe_path.blood` | Separar `SafePathSet` de `SafePath.open` |
| 538 | `apps/release/publish.blood` | Separar planejamento de upload/reconciliação |
| 519 | `apps/cli/render.blood` | Separar renderizadores de status/doctor/help |
| 513 | `packages/contracts/wire.blood` | Separar tipos DTO do parser de mensagens cliente |
| 504 | `apps/cli/exec.blood` | Separar elevação/sudo do despacho de comandos |

*(Arquivos `*_tests.blood` > 500 linhas: `operations_tests.blood` 2020, `vertical_slice_tests.blood` 1402, `host_tests.blood` 1251, `cdp_tests.blood` 1070, `machine_tests.blood` 1004, `gateway_tests.blood` 980, `installer_tests.blood` 975, `network_tests.blood` 804, `replay_tests.blood` 783, `session_tests.blood` 762, `cli_tests.blood` 622, `activation_tests.blood` 618, `plugins_tests.blood` 617, `http_tests.blood` 606, `recover_tests.blood` 599, `fetch_tests.blood` 560, `exec_tests.blood` 533.)*

## Testes e confiabilidade

- **Sleeps em testes encontrados:** 6 ocorrências (`apps/controller/network_tests.blood:103`, `apps/daemon/vertical_slice_tests.blood:1084,1348`, `packages/platform/processes/spawn_tests.blood:311`, `packages/platform/tls_native/tls_native_tests.blood:14`, `packages/runtime/gateway_http/gateway_tests.blood:946`) — candidatas a flake sob carga pesada de CI.
- **Lacunas principais:**
  - Nenhum teste TLS/HTTPS de ponta a ponta em `apps/controller/network_tests.blood` (o teste atual valida que `https://` *falha* com `TODO(tls_native)`).
  - Nenhum teste de DNS real (apenas `LiteralResolver`/`StaticResolver`).
  - Nenhum teste de `is_forbidden_path` com update root sob um diretório chamado `data/` ou `settings/`.
  - Nenhum teste de backup com caminho de entrada > 100 bytes.
  - Nenhum teste de `apply_dir_mode` com symlink pré-existente no diretório destino em `apps/recover`.
  - Nenhum teste em `apps/installer` cobrindo disco cheio real (`statvfs`).

## CI — `.github/workflows/*` vs. `justfile`

- Jobs obrigatórios em `ci.yml`: `rust` (executa `just check-blood` dentro de `zerodeck-blood-dev:0.0.22`), `deny` (`just deny`), `python`, `frontend`, `docker` (`just check-runtime`), além de `python-tests`, `website`, `lifecycle` (`just test-lifecycle && just test-recovery`) e `privileged` (`just test-privileged`).
- **Jobs gated com `if: false` (`TODO(#17)`):**
  1. `.github/workflows/preview.yml:51` (`publish`)
  2. `.github/workflows/qualify-release.yml:95` (`qualify`)
  3. `.github/workflows/release.yml:47` (`cut`)
  4. `.github/workflows/release-pipeline.yml:155` (`build`)
  5. `.github/workflows/release-pipeline.yml:505` (`aliases`)
  6. `.github/workflows/channels.yml:50` (`sign`)
- **Risco de vermelho:** `release-pipeline.yml:prepare` (linha 42) **não** tem `if: false` e chama `just release candidate --verify` (stub `TODO(13b)`). `ci.yml:check-runtime` comenta que `_dist`/package segue gated (`TODO(#16/#17)`), embora os smoke tests de runtime/browser rodem.

## Confirmados resolvidos da wave 2

Todos os itens abaixo da `notes/blood-review-wave2.md` foram conferidos no head `04c0fcd` e estão resolvidos (não repetidos como achados):

- **#1 (subcomandos systemd em `zerodeckctl`)** — `apps/controller/main.blood:515-525` aceita e despacha `exec-current`, `apply`, `recover-after-apply`, `recover-boot`, `recover`, `admin` e `steam-preflight`.
- **#2 (drop de privilégio em workers de plugin)** — `apps/daemon/worker.blood:463-482` chama `req.drop_privs(uid, gid, cfg.host_groups)` quando `is_root && !plugin.root_flag` e recusa se `uid == 0` ou identidade ausente (nota residual de fail-open em `euid == .None` registrada no achado #15).
- **#3 (jail de assets ancorado na raiz)** — `apps/daemon/assets.blood:253-270` ancora `SafePath` em `plugins_dir`/`data_dir` em vez de subraízes controladas pelo plugin.
- **#5 (`check_ownership` observando `st_uid` real)** — `packages/platform/storage/safe_open.c:66-76` (`lstat`), `safe_open.blood:68-86`, `packages/lifecycle/host_fs/fs_ops.blood:580-615`.
- **#6 (`set_file_mode` resistente a `umask`)** — aplicado em `storage/durable.blood`, `host_fs/fs_ops.blood` e `apps/recover/recover.blood` (nota residual de `O_NOFOLLOW` em `apply_dir_mode` registrada no achado #4).
- **#7 (preservação de modos por entrada no backup/restore de journal)** — `host_fs/journal_io.blood` e `apps/recover/recover.blood` gravam/restauram `.modes` (notas residuais de O(N²) e parse estrito nos achados #13 e #14).
- **#8 (scoping de `state/trust.json` em `recover` e `host`)** — ambos delegam para `is_forbidden_path` em vez de cópias antigas (bypass de segmento `data`/`settings` no helper compartilhado registrado no achado #2).
- **#9 (TOCTOU no `op_restore`)** — `apps/controller/operations_restore.blood:106-198` abre o arquivo uma vez com `ReadNonBlockNoFollow`, calcula SHA-256 pelo mesmo `fd` e passa o `fd` para `TarReader.from_fd`.
- **#10 (incompatibilidade backup/restore e buffering total)** — `operations_backup.blood` faz streaming de 64 KiB em temp `0600` e `operations_restore.blood` usa `TarLimits` compatível com `allow_writable_modes: true` e teste > 64 MiB.
- **#11 (`ops_activate_generation` real)** — `apps/controller/operations_activate.blood` usa `begin_journal`, para/inicia `zerodeck.service`, verifica `/readyz` e commita/faz rollback do journal.
- **#13 (`/fetch` em streaming no daemon)** — `packages/runtime/gateway_http/server.blood:350-407,659-720` liga o streaming com backpressure ao daemon vivo.
- **#14 (reserva ilimitada por header WS)** — `packages/runtime/ws_session/frame.blood:177-186,315-320` limita reserva inicial e contabiliza `cap()` em `bytes_retained()`.
- **#15 (`parse_ws_inbound` estrito)** — `apps/daemon/dispatch.blood:52` delega integralmente para `contracts.wire.parse_client_message`.
- **#16 (IDs de job `rust`/`deny` no CI)** — `.github/workflows/ci.yml:35,59` restaura ambos os IDs exigidos.
- **#18 (versão única nos 7 apps)** — `tools/check-version.sh` verifica que todos os apps consomem `contracts.version.DECLARED_VERSION` (ou `recover/version.blood`); `check-version: ok (0.1.7)`.
- **#19 (Ed25519 auditado em `trust_crypto`)** — `packages/lifecycle/trust_crypto/sodium_ed25519.c` usa `libsodium` (`crypto_core_ed25519_is_valid_point` + `crypto_sign_verify_detached`), sem `std.crypto`.
- **#20 (timeout/SIGKILL no stop de worker)** — `apps/daemon/worker.blood:660` e `spawn.c:371-410` usam `wait_kill_timeout` (sinal ao grupo registrado no achado #9).
- **#21 (overflow em `cef_cdp/http_parse.blood`)** — aritmética checada em `parse_u64_dec`, `parse_hex_u64` e `try_decode_chunked`.
- **#22 (política de licença em CI)** — `tools/check-license.sh` ok (5 deps travadas) rodando no job `deny`.
- **#23 (UUID não-aleatório)** — `apps/controller/operations.blood` usa `std.Uuid.v4()`.
- **#24 (JSON estrito em `state`)** — `packages/lifecycle/state/` foi modularizado com `reject_duplicate_keys` e validação de `PreviewSession`.
- **#25 (SemVer 2.0.0 estrito em `trust`)** — `packages/lifecycle/trust/semver.blood` valida build metadata e rejeita zeros à esquerda no core e em identificadores numéricos de prerelease.
- **#26 (busy spin em `cef_cdp/http_client.blood`)** — `http_get_loopback` usa `sleep_pending_backoff` e `connect` recebe `timeout`.
- **#27 (clones O(n) em `replay/cache.blood`)** — substituídos por índice `completed_by_id`, fila `completed_order` com `order_head` e expiração lazy.
- **#28 (`existing_file_mode` com `0000`)** — `packages/platform/storage/durable.blood:116-127` distingue camada virtual de arquivo real `0000` via `root_layer_is_native`.
- **#29 (`op_reset_cef` sem `curl`)** — `apps/controller/operations_qam.blood:316` usa `net_fetch_loopback_auth_request` in-process (coberto por teste sem `curl` no `PATH`).
- **#30 (`/readyz` no `host_install`)** — `apps/installer/host_readiness.blood` consulta `/readyz` e valida versão, `build_id` e `invocation_id`.
- **#31 (probe real de Python)** — `apps/daemon/worker.blood:187-230` executa `python -c "import zerodeck_py_host"` com timeout.
- **#32 (streaming em `host_fs.copy_file_durable`)** — `packages/lifecycle/host_fs/fs_ops.blood:350-470` copia em chunks de 64 KiB via `read_some_max`.
- **#34 (split de `operations.blood` e `state.blood`)** — `operations.blood` reduzido para 201 linhas (fatiado em `operations_*.blood`) e `state.blood` fatiado em `state_{codec,json,parse,preview}.blood`.

## Verificação executada no container

Comando executado em `zerodeck-blood-dev:0.0.22-verify` (com cache `/root/.cache/blood` montado):

```text
blood check                              -> ok: check (exit 0)
BLOOD_OFFLINE=1 blood test --engine native
                                         -> ok listed=0 picked=652 executed=652 passed=652 failed=0 skipped=0 refused=0 (exit 0)
./tools/check-graph.sh                   -> check-graph: ok (42 pacotes) (exit 0)
./tools/check-version.sh                 -> check-version: ok (0.1.7) (exit 0)
./tools/check-license.sh                 -> check-license: ok (5 dependencias travadas, licencas e origens verificadas) (exit 0)
```
