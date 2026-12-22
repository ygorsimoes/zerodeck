# Análise completa — ZeroDeck

Data: 2026-12-22. Quatro frentes independentes (core/server, plugin-host/cef, CLI/TUI/updater, frontend/website/docs), cada uma com relatório próprio:

- `notes/analysis-core-runtime.md`
- `notes/analysis-plugins.md`
- `notes/analysis-cli.md`
- `notes/analysis-web-docs.md`

Método: leitura do código com evidência `file:line`, sem edição de código. Severidade: Crítico | Alto | Médio | Baixo.

## Contagem

| Frente | Crítico | Alto | Médio | Baixo | Total |
|---|---:|---:|---:|---:|---:|
| core + server + platform + protocol | 1 | 1 | 8 | 5 | 15 |
| plugin-host + cef + python host | 0 | 6 | 7 | 4 | 17 |
| CLI + TUI + updater + recover | 0 | 6 | 8 | 4 | 18 |
| frontend + website + docs | 0 | 3 | 11 | 5 | 19 |
| **total** | **1** | **16** | **34** | **18** | **69** |

## Prioridade 1 — Crítico

### O daemon root faz operações de filesystem por caminho dentro de `PRIVILEGED_PATH=/home/deck/homebrew`, um diretório sob o home do usuário `deck`; um symlink/rename trocado por plugin (que roda como `deck`) ou pelo usuário local redireciona escrita/extração/chmod root para fora do store.

**Evidência:** `deploy/systemd/zerodeck.service:19,30-31` (`User=root`, `PRIVILEGED_PATH=/home/deck/homebrew`); `crates/zerodeckd/src/main.rs:678` só emite `warn_about_writable_ancestors`; `crates/zerodeck-core/src/installer.rs:477-491` (`ensure_dir_0755`, `canonicalize(plugins_dir)` segue symlink, cria staging e extrai); `crates/zerodeck-core/src/archive.rs:156-168` (parent canonicalizado + `create_dir`/swap por caminho); `crates/zerodeck-core/src/installer.rs:1845-1885` (`ensure_dir_0755` aceita symlink via `fs::metadata`); o próprio `adopt-plugin` exige store root-only em `crates/zerodeck-updater/src/plugin_adoption.rs:111-124`, mas o caminho padrão do unit não é root-only (`docs/architecture/threat-model.md:122-123` assume isso).  
**Impacto:** Escalada de privilégio: um backend/frontend de plugin malicioso (roda como `deck`, lê `/auth/token` em loopback por design) pode trocar `plugins`/`homebrew`/`.extract-staging-*` por symlink ou renomear o diretório durante o staging e fazer o daemon root escrever/extrair/renomear arquivos como root em `/etc` ou outro alvo. O mesmo vale para o journal de instalação e `swap_staged_into_place`.  
**Correção:** Quando `euid == 0`, validar fail-closed `check_secure_ancestors(plugins_dir())` (como `adopt-plugin`/managed generation já fazem em `crates/zerodeckd/src/install.rs:85-94`) e exigir store fora do home do usuário (ex. `/var/lib/zerodeck` root-owned). Depois migrar staging/extração/swap/remoção para operações relativas a `dirfd` (`openat`/`renameat`/`unlinkat` com `O_NOFOLLOW`), nunca re-canonicalizando um caminho que o usuário pode substituir.

## Prioridade 2 — Alto (16 achados)


### core/server (1)

- **Timeout do WebSocket cancela (dropa) a future de mutações que o próprio código declara não cancel-safe; settings podem divergir entre disco e memória e instalações podem ficar com worker/inventário apontando para candidato já revertido.** — ``crates/zerodeck-server/src/ws/socket.rs:289-318` (`tokio::time::timeout_at(deadline, exec)` envolvendo `dispatch_call`); `crates/zerodeck-core/src/manager.rs:1270-1289` (comentário "Not cancel-safe"; escreve disco em `run_blocking` e só depois aplica em memória); `crates/zerodeck-core/src/manager.rs:601-638` (upsert + `spawn_checked_ready` + `pending.confirm`); `crates/zerodeck-core/src/installer.rs:780-800` (`PendingReplacement::drop` faz `rollback_unconfirmed` síncrono no thread async); `crates/zerodeck-server/src/ws/socket.rs:261-271` (install 30 min ainda é um timeout que cancela).`  
  Impacto: Se o timeout vencer durante `run_blocking` de `persist_settings`, o disco recebe o novo valor e a memória fica com o antigo; a próxima mutação clona a memória velha e sobrescreve o disco, perdendo a escrita anterior. Em `install_plugin`, cancelar durante `spawn_checked_ready`/`confirm` dropa `PendingReplacement`: o Drop reverte o diretório em thread Tokio (bloqueante, `remove_dir_all`) mas supervisor e `self.plugins` continuam anunciando o candidato, sem parar o worker.  
  Correção: Executar mutações em task destacada que roda até o fim e aplicar timeout apenas na espera pela resposta (`spawn` + `select`/canal); ou marcar explicitamente o ponto de não-cancelamento e nunca dropar a future depois de iniciar efeitos. Mover o rollback para `spawn_blocking` e, em cancelamento de install, parar o worker e restaurar o inventário.

### plugin-host/cef (6)

- **`python3 -B -m zerodeck_py_host` com `cwd=plugin_dir` permite sombreamento do host e da stdlib** — ``crates/zerodeck-plugin-host/src/runtime.rs:69-70,83-96` (reproduzido em `zerodeck-dev:local`: `plugin_dir/zerodeck_py_host.py` retornou `rc: 42 stdout: 'SHADOWED\n'`)`  
  Impacto: Com `-m`, o Python insere `os.getcwd()` (`plugin_dir`) em `sys.path[0]` antes de `PYTHONPATH`. Um plugin com `zerodeck_py_host.py`, `json.py`, `asyncio.py` ou `socket.py` na raiz substitui o host/stdlib antes do `runner.py` rodar, quebrando isolamento do host e contratos de startup/IPC (inclusive em plugins `root` que contenham módulo com nome conflitante).  
  Correção: Invocar um script bootstrap fora de `plugin_dir` (ou usar `python3 -B -I` passando caminho absoluto sem `PYTHONPATH`, e só então fazer `os.chdir(plugin_dir)` dentro do `runner.py` após importar `zerodeck_py_host` e stdlib).
- **Diretórios `settings/`, `data/` e `logs/` de plugins `"root"` não são validados quanto a dono ou symlink antes do uso privilegiado** — ``crates/zerodeck-plugin-host/src/supervisor.rs:920-943`, `crates/zerodeck-plugin-host/src/supervisor.rs:1404-1415`, `hosts/python/zerodeck_py_host/decky_api.py:51-71``  
  Impacto: `validate_worker_launch` checa `directory`, `entrypoint` e `PYTHONPATH`, mas ignora `settings/<dir>`, `data/<dir>` e `logs/<dir>`. Para `PrivilegeTarget::Root`, `ensure_plugin_dirs` passa `owner = None` (não faz `chown`). Se `deck` possuir `logs/<dir>` (ex.: plugin promovido para `root` ou pré-criado), `_build_logger` roda como `root`, executa `stale.unlink()` filtrando por `p.is_file()` (segue symlink) e abre `logging.FileHandler(target_log)` (segue symlink), permitindo truncamento/sobrescrita arbitrária de arquivos `root`.  
  Correção: Em `validate_worker_launch`, exigir `check_secure_ancestors` e posse `uid == 0` (sem symlink, sem `0o022`) para `settings/<dir>`, `data/<dir>` e `logs/<dir>` em workers `root`, e abrir logs em `decky_api.py` com `O_NOFOLLOW` + checagem de symlink antes de `unlink()`.
- **Janela entre `UnixListener::bind` e `secure_socket` + DoS determinístico em `accept_verified_native_socket`** — ``crates/zerodeck-plugin-host/src/supervisor.rs:1282-1290`, `crates/zerodeck-plugin-host/src/supervisor.rs:1340-1386`, `crates/zerodeck-plugin-host/src/supervisor.rs:1466-1503`, `deploy/systemd/zerodeck.service:13-30``  
  Impacto: `zerodeck.service` não define `UMask=0077` (padrão `0022`). `UnixListener::bind` cria `plugin.sock` antes de `secure_socket` aplicar `0o600` e `chown`, sob um caminho determinístico (`/run/zerodeck/ipc/<uid>/p-<fnv1a>` com modo `0711`). Qualquer usuário local que dispute essa janela e conecte primeiro faz `accept_verified_native_socket` matar o processo filho e abortar o startup (`validate_native_peer_uid`), causando DoS trivial.  
  Correção: Definir `UMask=0077` em `zerodeck.service`, usar diretório de socket `0700` pertencente ao `host_user` (ou nome imprevisível) e, em `accept_verified_native_socket`, fechar conexões com UID divergente e continuar o loop de `accept()` até `startup_timeout`.
- **`spawn_python_worker` não força `0700` em `data/<dir>` e `/plugins/{name}/data/*` é servido sem `X-Decky-Auth`** — ``crates/zerodeck-plugin-host/src/supervisor.rs:1227` (vs `:1273`), `crates/zerodeck-server/src/auth.rs:73-77`, `crates/zerodeck-server/src/routes/mod.rs:90`, `crates/zerodeck-server/src/routes/static_files.rs:150-165``  
  Impacto: Ao contrário do worker nativo (`Some(0o700)`), o worker Python chama `ensure_plugin_dirs(ctx, None)`, deixando `data/<dir>` legível conforme `umask` (`0755`). Em paralelo, `is_plugin_asset_path` isenta de autenticação todo `GET /plugins/{name}/*` — incluindo `data/` (o comentário em `auth.rs:73-75` sequer cita `data/`), expondo via loopback qualquer arquivo regular gravado em `DECKY_PLUGIN_RUNTIME_DIR`.  
  Correção: Alinhar `spawn_python_worker` com `Some(0o700)` para `data/<dir>` (e avaliar `settings/`/`logs/`). Se `data/` precisar permanecer público por paridade com Decky, atualizar o comentário/contrato em `auth.rs` e exigir subpasta pública explícita ou token quando não for asset estático.
- **`bootstrap-page.js` não trata `script.onerror` ao injetar `bootstrap.js` HTTP em `https://steamloopback.host`** — ``crates/zerodeck-cef/src/bootstrap-page.js:41-49`, `crates/zerodeck-cef/src/supervisor.rs:200-221``  
  Impacto: A tag `<script type="module" src="http://127.0.0.1:<port>/frontend/bootstrap.js?...">` não registra `onerror`. Se uma atualização do CEF/Steam bloquear o fetch por CSP, mixed-content ou firewall local, `window.__zerodeckBootstrap.status` permanece `'pending'`, nada chega a `POST /cef/bootstrap` e o supervisor esgota `confirm_timeout` (10 s) 3 vezes até cair em `safe_mode` sem registrar a causa do lado do navegador.  
  Correção: Registrar handler `error` em `bootstrap-page.js` para marcar `status = 'failed'` e disparar diagnóstico local/evento (e considerar expor a falha de carregamento da tag no retorno de status ou via segundo `Runtime.evaluate` de diagnóstico após timeout).
- **Descoberta de React/QAM depende de `Function.prototype.toString()`, nomes literais e `React.memo.type` gravável** — ``frontend/src/steam-globals.ts:357-361`, `frontend/src/steam/registry.ts:53-62`, `frontend/src/qam/native/discovery.ts:22-47`, `frontend/src/qam/native/adapter.ts:32-44,100-128``  
  Impacto: Três heurísticas quebram com atualizações do Steam/React/bundler: (a) `RUNTIME_SIGNATURES` casa strings literais de internals do React 19 (`'react.transitional.element'`, `'flushSync'`, etc.) no fonte da factory; (b) `registry.ts` e `qam/native/discovery.ts` buscam `'QuickAccessMenuBrowserView'` via `toString()` (`memoRenderer` ainda exige `entries.length === 1`); (c) `memoRenderer` exige `React.memo.type` com `writable: true` e `adapter.ts` exige `output.props.tabs` como array. Falhas de `RUNTIME_SIGNATURES` ainda empurram para `safe_mode` em vez de `incompatible`.  
  Correção: Centralizar e versionar assinaturas por build conhecida do Steam, emitir razão diagnóstica granular (`signature_miss`, `memo_frozen`, `shape_unknown`) e tratar ausência estrutural de runtime conhecido no caminho `incompatible` para não travar em `safe_mode`.

### CLI/TUI/updater (6)

- **`zerodeck-recover` e `journal.rs` silenciam erros de leitura em `last-committed`** — ``crates/zerodeck-recover/src/main.rs:116`, `crates/zerodeck-updater/src/journal.rs:271-273``  
  Impacto: `fs::read_to_string(...).unwrap_or_default()` e `.is_ok_and(...)` tratam `EACCES`/`EIO` igual a arquivo ausente (`""`), fazendo o recovery reverter uma transação já comitada.  
  Correção: Tratar somente `ErrorKind::NotFound` como marcador ausente e falhar fechado em qualquer outro erro de I/O.
- **Restauração não atômica e perda de modos/symlinks no recovery (`zerodeck-recover` e `journal.rs`)** — ``crates/zerodeck-recover/src/main.rs:176-197`, `crates/zerodeck-recover/src/main.rs:229-236`, `crates/zerodeck-updater/src/journal.rs:321-323``  
  Impacto: `fs::copy` segue symlinks no destino e pode truncar arquivos em queda de energia; `set_permissions` roda após a cópia (janela com `umask` aberto) e só no topo; `remove_dir_all` precede `copy_tree`, que segue symlinks e descarta permissões dos filhos.  
  Correção: Restaurar em temp file/dir no mesmo filesystem com modo aplicado antes de `rename()`, checar `symlink_metadata` no destino e preservar modos/rejeitar symlinks em `copy_tree`.
- **`zerodeck upgrade --check` roda sem `sudo`, divergindo de `zerodeck update`** — ``crates/zerodeck-updater/src/bin/zerodeck.rs:250`, `crates/zerodeck-updater/src/bin/zerodeck.rs:256`, `crates/zerodeck-updater/src/bin/zerodeck.rs:358-388``  
  Impacto: Ambos delegam exatamente para `zerodeckctl update --check-only --read-only --root ...`, mas `needs_privilege` retorna `true` para `Update` e `!cli.check` (`false`) para `Upgrade`, fazendo `upgrade --check` falhar ao ler estado de `root`.  
  Correção: Unificar `needs_privilege` para `Upgrade { .. } => true` e permitir `--offline` quando `--check` estiver presente.
- **`zerodeck backup --check` grava o arquivo mesmo prometendo dry-run** — ``crates/zerodeck-updater/src/bin/zerodeck.rs:35`, `crates/zerodeck-updater/src/bin/zerodeck.rs:221-230`, `crates/zerodeck-updater/src/bin/zerodeck.rs:427-435``  
  Impacto: `--check` documenta `"Verify without changing anything"` e `supports_check` inclui `CommandKind::Backup`, mas `cli.check` nunca é lido no branch `Backup` — o arquivo `.tar.gz` é criado no disco.  
  Correção: Remover `CommandKind::Backup` de `supports_check` ou implementar validação sem escrita no `zerodeckctl backup`.
- **Pipes de `stderr`/`stdout` em `sudo` no `zerodeck-install` podem ocultar/travar prompts e progresso** — ``crates/zerodeck-updater/src/bin/zerodeck-install.rs:1529`, `crates/zerodeck-updater/src/bin/zerodeck-install.rs:1576-1595`, `crates/zerodeck-updater/src/bin/zerodeck-install.rs:1665``  
  Impacto: `authorize()` usa `.stderr(Stdio::piped())` e `capture_child_report()` lê com `read_line()` (bloqueia até `\n`), prendendo qualquer prompt sem quebra de linha no fallback de `stderr`; `switch_preview()` usa `.output()`, escondendo todo progresso ao vivo e podendo suprimir saídas de `sudo`.  
  Correção: Gravar o `ChildReport` JSON em arquivo `0600` (ou FD dedicado) dentro de `$dir` e herdar `stdin`/`stdout`/`stderr` do terminal em `authorize()` e `switch_preview()`.
- **`zerodeck-install --pr N` instala o baseline oficial antes de validar/confirmar o preview** — ``crates/zerodeck-updater/src/bin/zerodeck-install.rs:863-895``  
  Impacto: `install_channel(&baseline, ...)` altera o host antes de chamar `preview_plan()` e `confirm_preview()`. Se o preview falhar/expirar ou o usuário cancelar com `n`, o baseline permanece instalado.  
  Correção: Resolver e exibir `preview_plan()` antes de confirmar e instalar o baseline (ou explicitar no prompt do baseline que ele será mantido mesmo se o preview for cancelado/falhar).

### frontend/website/docs (3)

- **`zerodeck update --check` não registra o resultado que o guia promete e que o painel lê** — ``docs/guides/steamdeck.md:280-281` diz “verifies the signed channel and records the result”; `crates/zerodeck-updater/src/bin/zerodeck.rs:358-362` mapeia o comando público para `update --check-only --read-only`; `crates/zerodeck-updater/src/main.rs:1047-1061` só chama `record_selection_best_effort` quando `!read_only`; `docs/architecture/wire-protocol.md:84` diz que `update_status` espelha `state/update-check.json`; `frontend/src/qam/view.ts:243-257` manda rodar `zerodeckctl update --check-only` para registrar`  
  Impacto: Quem segue o guia nunca alimenta `state/update-check.json`; o painel continua em “Nenhuma verificação registrada”/`never` mesmo após o comando documentado; há contradição interna com `docs/guides/steamdeck.md:137` (“changes nothing”)  
  Correção: Decidir a semântica: ou o guia passa a indicar `zerodeckctl update --check-only` (ou habilitar o timer) para gravar o estado, ou o comando público deixa de ser `--read-only`; alinhar guia, README e mensagens do painel
- **Guia afirma que a área de atualização do painel é somente leitura, mas o frontend expõe controles privilegiados de plano/apply/rollback/uninstall** — ``docs/guides/steamdeck.md:336` (“The panel's update area is read-only. Installing, changing channels and rolling back stay explicit.”) vs `docs/guides/steamdeck.md:215-219`; `frontend/src/qam/app.ts:446-472`; `frontend/src/qam/system/panel.ts:256-364`; `frontend/src/qam/system/api.ts:35-53`; `docs/architecture/wire-protocol.md:184-207``  
  Impacto: Expectativa de segurança errada: o painel cria planos, dispara `zerodeck/system/check`, `apply`, `rollback`, `uninstall` e `switch` (com autorização externa obrigatória); o guia diz o oposto e se contradiz na mesma página, dificultando entender que “Aplicar plano” inicia `zerodeck-admin.service` como root  
  Correção: Reescrever a seção de updates do guia: “o painel prepara/cancela planos e mostra o comando; após autorização externa, Aplicar dispara o serviço root”; remover a afirmação de somente leitura
- **Guard de incompatibilidade do QAM nativo é ineficaz: nunca recebe `steamBuild` e é recriado a cada mount** — ``frontend/src/index.ts:323-331` (só passa `nativeRenderer`); `frontend/src/qam/host.ts:113-125` (adapter sem `steamBuild`/`guard`); `frontend/src/qam/native/adapter.ts:53,99` (`new QamGuard()` por adapter); `frontend/src/qam/native/guard.ts:16-24` (`blockedBuild` só é setado se `build !== undefined`; `canAttempt(undefined)` é sempre `true`); `docs/architecture/steam-ui-bridge.md:39` promete `guard_open` (“Stop retrying this incompatible build”)`  
  Impacto: Um cliente Steam estruturalmente incompatível é reprobeado a cada reinjeção/mount sem backoff persistente; o caminho `guard_open` documentado nunca ocorre; contraria o orçamento “QAM reinjections: no unbounded attempts” (`docs/architecture/performance-budget.md:29,37`)  
  Correção: Passar o build Steam real para o adapter/guard e persistir o bloqueio por build (por exemplo em `state/` via daemon ou estado de página), testando dois mounts consecutivos com o mesmo build incompatível

## Relatórios completos

Os 69 achados, com evidência e correção para cada um, estão nos quatro arquivos listados no topo.
