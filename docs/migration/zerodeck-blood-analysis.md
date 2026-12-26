# ZeroDeck em Blood — análise aprofundada e plano para um único PR

**24 de dezembro de 2026 · segunda passada, com execução real do compilador**

Este documento substitui a análise anterior (`ZeroDeck-Blood-Plano-PR-Unico.md`). Ela foi feita só lendo o GitHub, sem compilar nada. Esta foi feita com o compilador na mão: instalei o Blood v0.0.22 (SHA-256 conferido), compilei e executei três programas, medi o que importa e li o código-fonte das duas árvores no commit exato. Onde a análise anterior erra ou está desatualizada, eu digo qual é o erro, com a linha que prova.

Referências fixas:

- ZeroDeck `60461e7` (main de 24/12/2026) — 169 arquivos Rust, 97.213 linhas (conferido)
- Blood `v0.0.22` = `0d07ddcf` (24/12/2026 05:02 UTC); `dev` já estava 529 commits e 1.920 arquivos à frente 10 horas depois

---

## 0. Veredito

**Tecnicamente viável, com uma condição dura: o supervisor de processos precisa de um shim C obrigatório.** Não é "se necessário" como o plano anterior dizia — o `std.sys.Process` do Blood 0.0.22 só sabe executar até o fim (`Process.run` com captura). Não existe API pública para abrir um filho de vida longa com socketpair, credenciais trocadas e sinal de morte do pai. Tudo o que o `zerodeck-plugin-host` faz depende disso.

**O ganho não vem da troca de linguagem.** Vem de três coisas que a troca força a fazer: efeitos declarados nas assinaturas, capacidades verificadas por pacote, e um verificador de modelos (`pkg/verify`) que hoje o ZeroDeck não usa para nada. Se a migração for só "Rust → Blood com o mesmo desenho", o risco é alto e o retorno é zero. A proposta deste documento é usar o PR para trocar a dívida de testes por provas.

**O que eu medi (Linux x86-64, 2 vCPU, glibc 2.43, Clang 21):**

| Medição | Valor | O que decide |
|---|---|---|
| `hello world` | 101.560 B, só `libc.so.6`, 1 thread, 1,9 MiB RSS, ~2 ms de partida | o orçamento de 16 MiB e 150 ms é folgado |
| Servidor HTTP com rotas, JSON derivado, Mutex compartilhado | 855.928 B, 2,75 MiB RSS ocioso, `p95` de **1,31 ms** em 200 GET com conexão nova | `pkg/http` serve, e serve rápido |
| 1.024 conexões TCP abertas e ociosas | 3,03 MiB RSS, 1 thread | a conta de 17 GiB do plano anterior não se materializa: o reactor é uma thread |
| Build a frio do projeto HTTP (baixa `http`, `tls`, `schedule`) | 24,97 s | custo de CI aceitável; incremental é muito menor |
| Dois builds limpos em diretórios diferentes | **SHA-256 idêntico** | identidade de build pode ser derivada do próprio binário |
| Piso de símbolos glibc do binário produzido | `GLIBC_2.34` | o README promete 2.27; o piso real é o da imagem de build — precisa ser fixado e verificado |
| `blood test` (1 teste) | 2,16 s | o runner tem custo fixo; suíte de ~1.000 testes precisa ser medida no commit 04 |
| Churn do compilador | 4 releases em 3 dias; 529 commits, 1.920 arquivos em ~10 h | fixar 0.0.22 é obrigatório e **vai** ficar velho durante a migração |

---

## 1. Método

Lido (código e docs): `zerodeck` em `60461e7` (Cargo.toml de todos os crates, `AGENTS.md`, `CONTRIBUTING.md`, `deploy/systemd/zerodeck.service`, workflows, `routes/mod.rs`, `ws/dispatch.rs`, `supervisor.rs` 1540-1660, `args.rs`, `filepicker.rs`); `blood` em `v0.0.22` (`docs/guide/*`, `std/sys/{fs,net,unix,process,process/spawn,process.blood,signals}.blood`, `std/crypto/ed25519.blood`, `std/meta/json.blood`, `std/json*`, `pkg/http/{README,package.blood,websocket.blood,server/reactor.blood,client/*}`, `pkg/{zip,tls,tui,pty,watch,crypto}`, `docs/guide/packages.md`, `SECURITY.md`).

Executado: `blood --version`, `blood new`, `blood pkg add http` (e a recusa de aprovação de capacidades), `blood pkg lock`, `blood build`, `blood test`, servidor sob carga, 1.024 conexões, `objdump -T`, builds reproduzíveis; `gh api` da proteção de branch; contagem estática de rotas, atributos serde e testes.

Não executado: nada no Steam Deck, nada com Game Mode, nada de CEF real, nada privilegiado. Tudo que é de privilégio continua marcado como **não provado**.

---

## 2. Correções ao plano anterior

| # | O que o plano anterior dizia | O que a v0.0.22 tem de fato | Impacto |
|---|---|---|---|
| C1 | `Fs.write_atomic` omite sincronização; "implementar via descritor os modos explícitos, escrita exclusiva e publicação durável" | `std.sys.Fs.write_durable(path, bytes, SyncMode)` faz temp exclusivo (`O_EXCL`), fecha antes do rename, faz rename atômico e **flush do diretório pai**; `sync_dir_os`; superfície `_os` completa (OsPath) | Não é implementar, é **validar** semântica e escolher a API. Trabalho cai de dias para horas |
| C2 | `Fs.list` omite nomes inválidos em UTF-8 | `Fs.list_lossless(dir) -> std.os.DirListing` devolve os inválidos em separado; existem `open_mode_os`, `stat_os`, `rename_os`, `create_dir_mode_os` | Mesmo caso: usar a API lossless na verificação de integridade |
| C3 | JSON: "definir três políticas" e risco de divergência em floats | `std.json.emit` formata `f64`/`f32` **byte a byte como o `serde_json`** (fmt `zmij`), e o `@derive(std.Json)` cobre `flatten`, `tag`, `untagged`, `deny_unknown_fields`, `rename_all` (snake/camel/kebab/Pascal) | Risco de código bem menor. O que sobra é: **ordem de chaves** (serde_json sem `preserve_order` ordena; Blood preserva inserção), **texto do número** em `Value`/`Doc`, **chave duplicada**, inteiro vs. float, e domínio de 53 bits |
| C4 | Assinatura: `verify_strict` exige provedor externo; "nenhuma primitiva própria" | `std.crypto.ed25519_verify_bytes` já exige `S < L` canônico, `R` canônico e chave em ordem prima (semanticamente igual ao `verify_strict`); há `ed25519_sign`, `ed25519_public`; **e é não auditado** (a política diz para não usar cripto em produção) | A decisão deixa de ser "não existe" e passa a ser "usar `std.crypto` + vetores oficiais, ou libsodium estático via FFI". Recomendo libsodium (ISC, na allowlist) só no assinador offline; ver §5.6 |
| C5 | Supervisor: "usar uma fronteira FFI pequena **se necessário**" | `std.sys.Process` é `posix_spawn` com conjunto fixo de ações (stdin nulo, cwd, stdout/stderr em pipe) e **não expõe** spawn de vida longa, `setgroups`/`setgid`/`setuid`, `PR_SET_PDEATHSIG`, nem herdar um fd arbitrário. `std.sys.Unix.pair()` cria sockets com `SOCK_CLOEXEC` | O shim é **obrigatório** e é o caminho crítico. O próprio Blood faz isso: `pkg/pty/pty.c` (983 linhas) usa `fork` + `execve` + pipe de erro CLOEXEC. Precedente e modelo de revisão |
| C6 | Prontidão: o serviço é `Type=notify` | Não há `sd_notify`/`NOTIFY_SOCKET` em std nem em pkg | Falta um provedor de ~30 linhas (sendto em socket de datagrama Unix). Pequeno, mas é gate de partida do daemon |
| C7 | "Fuzz com Tape não substitui cargo-fuzz; sem cobertura" | `blood test --fuzz N\|Ns`, `--seeds`, `--replay`, `--trace`, `verify` (property + model checking + linearizability), builds `--asan/--tsan/--ubsan`, `lint`, `bench` com gate de regressão. **Não há** cobertura por linha | O plano de provas fica mais forte do que o do Rust em modelo e sanitizers, e sem equivalente ao `llvm-cov` |
| C8 | WS: "provar servidor e cliente CDP em separado", decodificador por frame | O servidor HTTP do Blood tem reactor (epoll, slab por conexão, timer wheel), `101 Switching Protocols` com `on_upgrade_detach` e `Duplex`, mas o WS é só uma camada de helpers (`ws_encode_frame`, `ws_decode_frame`, `websocket_accept_key`) | Semântica de WS do ZeroDeck (reassemblagem até 16 MiB, ping 30 s, 64 executando/1.024 aguardando, 256 global, códigos de fechamento, `TooManyPendingCalls`) é **código novo** (~800-1.200 linhas de Blood). O plano anterior subestimou isto como "provar" |
| C9 | "Fixar `toolchain: 0.0.22`" e comparar dois builds | Build reproduzível confirmado; mas o compilador muda por hora e as dependências `.Blood` são resolvidas **na tag do compilador** (`refs/tags/v0.0.22`), com `blood pkg lock` guardando hash blake3 e commit | Fixar é certo; **faltava o protocolo de re-fixar**: cada bump de toolchain refaz `blood pkg update` e pode quebrar a API de `pkg/http`, `pkg/tui`, `pkg/tls` |
| C10 | Execução em um PR com 15 commits revisáveis | `CONTRIBUTING.md` manda **squash merge** e "manter o PR pequeno"; proteção exige `rust, deny, python, frontend, docker` com `strict: true`; 0 aprovações obrigatórias; CI ~13 min | O squash destrói a série de commits que o plano assume. Precisa de decisão explícita: merge commit, commits `refactor(...)` (fora das notas de release) e exceção registrada na ADR. Ver §7.2 |
| C11 | Contagens | 169 arquivos/97.213 linhas, 13 `Cargo.toml`, 2 `Cargo.lock`, 44 arquivos TS, 889 atributos de teste, 22 fixtures: **tudo confere** | Manter como base |
| C12 | `CARGO_PKG_VERSION` "ainda há usos" | 23 ocorrências em `crates/`, 313 atributos `#[serde(...)]` em `crates/` | Números para a tabela de paridade: 23 sites de versão, 313 pontos de contrato JSON |

---

## 3. O que o Blood 0.0.22 é, para efeito desta migração

| Necessidade do ZeroDeck | O que existe em 0.0.22 | Situação |
|---|---|---|
| HTTP/1.1 servidor + rotas + HEAD + estáticos | `pkg/http` (server, router, static, SSE, HTTP/2, upgrade) | **Usar**; validar CORS, `?auth=`, prevalência de rotas `/plugins/{name}/...` e condicional |
| WebSocket servidor | helpers de handshake/frame + `101` detach | **Construir** a sessão em cima (§5.4) |
| WebSocket cliente (CDP) | `pkg/http/client/ws_client` | **Validar** contra o CEF simulado |
| Cliente HTTP com política (DNS pin, redirect limitado, sem proxy) | `ClientFetch`/`Client.Reactor`: `max_redirects`, bloqueio de IP privado, `allow_http`, timeouts por fase, `execute_all` | **Validar** contra `http_policy.rs`; a semântica de pin de endereço precisa conferir salto a salto |
| TLS de saída (catálogo, GitHub, download de plugin) | `pkg/tls`, `pkg/http/tls` — **não auditados** | **Decidir**: provedor nativo (mbedTLS/OpenSSL estático via FFI) para o runtime; `pkg/tls` no máximo em teste |
| ZIP (arquivo de plugin, streaming, ADR 0006) | `pkg/zip` é buffer inteiro em memória; `std.compress.deflate/gzip/zstd` existem; `pkg/tar` é incremental | **Construir** leitor incremental sobre `std.compress.deflate` + `pread` + CRC; fuzz com o corpus do `zip_extract` |
| TAR + gzip | `pkg/tar` incremental + `std.compress.gzip` | **Usar** |
| Processos/supervisão de workers | `Process.run` apenas; `pkg/pty` tem `pty.c` | **FFI obrigatória** (§5.5) |
| Socketpair, credenciais do par | `std.sys.Unix.{pair,pair_nonblocking,peer,listen_with_mode}` | **Usar**; herdar o fd exige o shim |
| inotify / watcher | `pkg/watch` (Linux/darwin/windows, com testes de slab) | **Usar** |
| JSON serde-compatível | `std.json` + `@derive(std.Json)` | **Usar**; residuais em §6.1 |
| `fsync` durável, `O_EXCL`, modo 0600 | `write_durable`, `save_atomic(Durability)`, `sync_dir_os`, `open_mode_os` | **Usar** |
| SHA-256, base64, hex, UUID | `std.crypto.sha256`, `std.enc`, `std.uuid` | **Usar** |
| Ed25519 verify/sign | `std.crypto.ed25519`, não auditado | **Decidir** (§5.6) |
| TUI (dashboard) | `pkg/tui` (retained-frame, kit, `pkg/terminal` com hooks `blood_restore_abnormal_exit`) | **Usar**; provar restauração de terminal em trap/sinal |
| Concorrência | `scope`/`fork`/`all`/`race`/`with_timeout`, `PoolTasks` (threads), `Mutex`/`Channel`/`Shared`/`Atomic`, `std.sys.Poller` | **Usar**; modelo em §5.4 |
| Relógio/ambiente simuláveis | `Clock.Test`, `Env.Test`, `Stdio.Capture`, `MemFs`, `std.sim`, `SimClock` | **Usar nos testes** — é o que permite os 10 checkpoints sem relógio real |
| Prova de invariantes | `pkg/verify` (property, shrink, replay, model checking, linearizabilidade, mutantes) | **Usar** — hoje o ZeroDeck não tem equivalente |
| `sd_notify` | ausente | **Construir** (~30 linhas) |
| Cobertura por linha | ausente | **Lacuna aceita**: trocar o job por matriz de caminhos/transições, como o plano anterior já dizia |
| Fuzzing nativo guiado | `--fuzz` roda na VM; não é libFuzzer/AFL | **Lacuna parcial**: usar `--fuzz` + corpus + builds ASan/UBSan do binário nativo |

---

## 4. Riscos, na ordem em que decidem o projeto

| # | Risco | Evidência | Mitigação | Critério de parada |
|---|---|---|---|---|
| R1 | **Compilador pré-alfa em movimento** | 4 releases em 3 dias; 529 commits/1.920 arquivos em 10 h; `dev` quebra API de `pkg/http` (43 arquivos), `pkg/tui` (41), `pkg/verify` | Fixar `toolchain: "0.0.22"`, `blood pkg lock` versionado, cache de `BLOOD_PKG_CACHE` na imagem, `BLOOD_OFFLINE=1` no build. Re-fixar só em checkpoint (semanal), com canário: `blood check` + suíte congelada + diff das 44 TS | Re-pin que quebra mais de 2 módulos → congelar mais uma semana, não reescrever |
| R2 | **Spawn privilegiado** | `std.sys.Process` não expressa o contrato; supervisor.rs 1603-1643 usa `setpgid`, `setgroups`, `setgrupos`, `setresgid`, `setresuid`, `PR_SET_PDEATHSIG`, checagem de `getppid`, `fcntl` para limpar `FD_CLOEXEC`, fd herdado via `--fd` | `platform/processes/spawn_c`: um `.c` local de ~200 linhas (`fork`, `setpgid`, `setgroups`, `setgid`, `setuid`, `prctl(PR_SET_PDEATHSIG)`, `getppid`, `dup2` do fd herdado, `execve`, pipe de erro CLOEXEC) exposto por `extern service` com lista explícita de símbolos e `allow_ffi` só nesse pacote | Falha em qualquer um dos 10 cenários privilegiados, ou zumbi/órfão após `kill -9`, ou vazamento de fd → não avançar |
| R3 | **Cripto e TLS não auditados** | `SECURITY.md` do Blood; `pkg/tls`, `std.crypto`, `pkg/jwt`, `pkg/bls` na lista | Runtime: TLS por provedor nativo revisado (mbedTLS ou OpenSSL, ambos Apache-2.0 na allowlist), estático, com nome original para SNI e verificação de cadeia; `pkg/tls` proibido no grafo de produção por regra de CI. Assinatura: libsodium (ISC) no assinador offline | Se só houver caminho cripto não auditado em produção → PR continua rascunho |
| R4 | **Paridade JSON/DTO** | 313 atributos serde; 44 TS; 22 fixtures; `serde_json` sem `preserve_order` (ordem de chave é **alfabética**), Blood preserva inserção | Congelar as 44 TS antes como golden; gerador Blood comparado byte a byte; três políticas explícitas (§6.1); corpus diferencial com os casos sujos (`1`, `1.0`, `1e0`, `-0`, duplicado, escape, campo ausente) | Qualquer divergência não classificada como equivalência ou correção deliberada com teste |
| R5 | **WebSocket próprio** | Só há helpers de frame | Extrair a máquina `ws_session` pura (reassemblagem, contas de bytes, prazos, quota por conexão) testável com relógio simulado; o socket vira adaptador | Teste dos 16 MiB, fragmentação, controle intercalado, cliente que não lê, e `TooManyPendingCalls` sem derrubar o ping |
| R6 | **Memória e concorrência** | Medi 3,03 MiB com 1.024 conexões; reactor de 1 thread | Modelo em §5.4: reactor só para I/O; mutação em pool limitado; nenhum mutex através de I/O; orçamento global contado em bytes retidos | Pico medido com fixtures lentas acima do teto definido → rever quotas antes do merge |
| R7 | **Processo de revisão** | Squash merge no CONTRIBUTING; checks obrigatórios `strict`; 13 min de CI | §7.2: merge commit, commits `refactor(...)`, ADR 0023, tabela de revisão por intervalo, rebase semanal | Regra de squash aplicada → série de commits perdida; decidir antes de abrir o PR |
| R8 | **Pipeline de release** | Cut é por tag; `release.rs` lê `Cargo.toml` de tags antigas; `CARGO_PKG_VERSION` em 23 pontos | `VERSION` + leitura histórica como texto + gerador de constantes; remover `Cargo.toml` só depois dos 23 sites | Se o planejador de release divergir em dry-run → bloqueia o corte, não o PR |
| R9 | **ABI de host** | Piso medido `GLIBC_2.34`; imagem de build Ubuntu 26.04 | Fixar imagem de build (Debian 12 ou Ubuntu 22.04) e reportar piso de glibc e dependências ELF por artefato; CPU `BLOOD_CPU=generic` se preciso | Binário depende de biblioteca ausente na imagem limpa → não publicar |
| R10 | **Escopo do release tooling** | `zerodeck-release` = 13,2 mil linhas (13,6%), só CI, único lugar com chave privada | Portar por último (commit 13), isolado em `apps/release`, com assinador separado e offline (`tools/sign`, lê chave de fd, sem rede) | Se a assinatura não tiver paridade de vetores → manter em draft, não usar `std.crypto` "porque funciona" |

---

## 5. Arquitetura proposta

### 5.1 Filosofia (o que eu mudaria no ZeroDeck, não só no código)

1. **O efeito é a arquitetura.** No Blood, `needs { S }` e `fails { E }` são a assinatura da porta, e `caps` no `package.blood` é a permissão. Hoje o ZeroDeck diz isso em prosa no `AGENTS.md`; no destino o compilador recusa. Regra: módulo de domínio com `caps: []`; E/S só em adaptadores; `main` é o único lugar com `provide`.
2. **Uma autoridade por máquina de estado, com decisão pura.** já está no plano anterior; a diferença é que agora a decisão pura vira função total testável com `Clock.Test` e verificável com `verify`.
3. **Uma transação durável, um kernel.** O ZeroDeck tem **cinco** protocolos de recuperação independentes (journal de plugin, `UpdateState` v2, journal de host, manifesto de restore, trust), cada um com seu leitor, seu marcador e seu limite de bytes — e o `zerodeck-recover` lê journal inteiro enquanto o controlador limita a 1 MiB. No destino: um pacote `lifecycle/journal` com o kernel (escrever intenção, publicar, confirmar marcador, reconciliar) e cinco esquemas finos. O recuperador continua com **parser próprio** (é de propósito), mas compartilha o **corpus congelado** com o controlador: as duas implementações têm de concordar nos mesmos 30 journals adversariais.
4. **Versão e identidade com um único escritor.** `VERSION` na raiz, constantes geradas, leitura de `Cargo.toml` antigo só como texto para tags históricas. `zerodeck-install`, `zerodeckctl`, `zerodeckd` leem a mesma constante gerada.
5. **Prova acima de exemplo.** Decisões duráveis ganham modelo em `verify` (nunca reexecutar mutação; trust nunca recua; janela de 300 s/900 s), codecs ganham property test, e o determinismo vem de `Clock.Test`/`MemFs`/`SimClock` antes dos testes com processo real.
6. **FFI é exceção contada.** Só `platform/providers/*` declara `ffi`; cada símbolo listado; cada pacote com `allow_ffi` justificado no `package.blood` e no documento de auditoria. Nenhum `ffi` em domínio. Nada de Rust dentro.

### 5.2 Estrutura de pastas (proposta)

```
workspace.blood                      # toolchain, grants, members
VERSION                              # único escritor da versão declarada
package.blood                        # (raiz) não; cada membro tem o seu
apps/
  daemon/            # zerodeckd       caps: Net, Fs, Process, Clock, Random, Tty?
  cli/               # zerodeck        caps: Fs, Process, Tty, Env, Clock
  controller/        # zerodeckctl     caps: Fs, Process, Net, Clock, Random
  installer/         # zerodeck-install caps: Fs, Process, Clock, Net
  recover/           # zerodeck-recover caps: Fs, Clock      (não depende de nada interno)
  release/           # zerodeck-release caps: Fs, Process, Net, Clock, Random
  signer/            # zerodeck-sign   caps: Fs (lê chave de fd), sem Net
packages/
  contracts/         # []                wire, ipc, admin, release, version, errors
  runtime/
    replay/          # []                admissão, deduplicação, respostas (máquina pura)
    gateway/         # Net, Clock        HTTP, WS, auth, rotas
    ws_session/      # []                máquina pura de WS (reassemblagem, quotas, prazos)
    inventory/       # Fs, Clock
    plugins/         # Fs, Process, Clock, Net
    workers/         # Process, Fs, Clock
    steam/           # Net, Clock
  lifecycle/
    journal/         # [] (kernel puro) + adaptador Fs no app
    selection/       # Net, Fs, Clock, Random
    trust/           # Fs, Clock
    generation/      # Fs, Clock
    activation/      # [] (máquina) + adaptador de serviço
    admin/           # [] (janela pura) + Fs/Process no adaptador
    host/            # Fs, Process, Clock
    backup/          # Fs, Clock
  platform/
    storage/         # Fs
    processes/       # Process + spawn_c (ffi)
    network/         # Net, Clock, Random  + tls_native (ffi)
    archives/        # Fs + streaming zip
    notify/          # Fs? (socket Unix)  sd_notify
  terminal/          # Tty, Env
contracts/           # descrições neutras: DTOs, rotas, casos públicos (fonte do gerador)
tools/               # gerador de DTO/TS, check-graph, check-no-rust, licenças
tests/
  compat/ lifecycle/ privileged/ fault/ fuzz/ fixtures/ models/
frontend/            # TS/React/Vite inalterado
hosts/python/        # host Python inalterado
deploy/  docs/  website/  .github/
```

Regras do grafo, verificadas em CI (`blood map` + script):

| Raiz | Pode conhecer | Proibido, inclusive transitivo |
|---|---|---|
| `daemon` | gateway, replay, ws_session, inventory, plugins, workers, steam, contracts | selection, trust, release, terminal, signer |
| `cli` | contracts, terminal | workers, steam, admin privilegiado, chaves |
| `controller` | selection, trust, generation, activation, admin, host, backup, journal | gateway, ws_session, steam, signer |
| `installer` | host, journal, contracts | gateway, steam, release |
| `recover` | **nada interno** | contracts de runtime, UpdateState, rede, processo |
| `release` | contracts/release, contracts/version, signer (IPC, não link) | runtime, terminal, plugins |
| `signer` | contracts/version | rede, runtime |

Contagem de pacotes: ~28, não 40. O critério não é "um conceito, um pacote": é **preciso de `package.blood` próprio quem precisa de conjunto de capacidades distinto, regra de importação ou teste isolado**. `ws_session` existe assim porque quero testá-lo sem socket e sem relógio real.

### 5.3 O que fica em outra linguagem

Igual ao plano anterior, e confirmo: TS/React/Steam CEF (`SP_REACT`, `SP_JSX`, `SP_REACTDOM`), host Python 3.10+ sem dependências, units systemd, Polkit, wrappers de instalação, scripts externos de teste. Blood só ganha a lógica que **decide** versão, geração, distribuição e supervisão — e o `justfile` continua sendo o contrato de comandos.

### 5.4 Concorrência e limites

Modelo:

- **Reactor** (o do `pkg/http`, 1 thread por instância, epoll + timer wheel): aceita, lê, escreve, reassembla WS, conta bytes, dispara prazos. Nunca chama plugin, nunca faz disco.
- **Fila de trabalho** (`std.sync.Channel` limitado) consumida por `PoolTasks` com largura fixa: só mutações. O daemon é **dono** da mutação; o assinante do socket só espera (é a correção que o plano anterior já trazia para o cancelamento por escopo — confirmada: o `scope` do Blood cancela e junta os filhos).
- **Quotas**: 16 MiB por mensagem (reassemblagem em `ws_session`), 64 executando e 1.024 aguardando por conexão, 256 executando no processo; **e um teto em bytes** (novo): soma de bytes retidos em conexões + trabalhos + resultados, contado no mesmo lugar que decide admissão, com recusa explícita antes de alocar cópia. Nada de descartar mutação já admitida para abrir espaço.
- **Prazos**: 60 s servidor / 65 s cliente; install/uninstall 30 min + 5 s; check/plan com máximos entre padrão e 180/120 s; resposta em 10 s; encerramento 12 s no daemon, 15 s na unit. Cada prazo com um lugar só; `with_timeout` na espera do resultado, nunca no trabalho já iniciado.
- **Estado** atrás de `Mutex`/`Shared` com seção crítica curta e sem await/IO dentro. O Blood trava: `Mutex` reentrante ou envenenado **trap** — então nenhum mutex pode ficar preso em caminho de erro; falha desbloqueia, mas o desenho tem de garantir saída única (é a razão a mais para a máquina pura).
- **Degradação medida**: 1.024 conexões ociosas custam 0,27 MiB no Blood. O teto de memória deve ser dominado por resultados retidos (cache de 256 conclusões × 16 MiB), não por conexões — o que dá um número concreto para o orçamento global.

### 5.5 Supervisão de workers (o shim)

`platform/processes/spawn_c` — pacote local com `ffi`, um `.c` e um `extern service`:

```
spawn(req) -> pid        # req: path, argv, envp, cwd, uid, gid, groups[], pgid, pdeathsig,
                         #      inherit_fd (opcional), stdin=null, stdout/stderr=pipe
```
- No filho: `setpgid(0,0)`; se `drop`: `setgroups`, `setgid`, `setuid`; `prctl(PR_SET_PDEATHSIG, SIGTERM)` **depois** da troca de credenciais (o kernel limpa no `setuid`); `getppid() != daemon_pid` → falha fechada; `dup2` do fd herdado limpando `FD_CLOEXEC`; `execve`; pipe de erro CLOEXEC para reportar o errno do `execve` (o mesmo desenho de `pkg/pty/pty.c`).
- O pai: fecha a cópia do fd do filho, guarda `pid`, lê stdout/stderr por pipes não bloqueantes, espera com `waitpid`/`pidfd`, associa o filho à geração do worker.
- Proibido: qualquer código Blood entre `fork` e `execve`.
- Testes (10 cenários privilegiados): queda de privilégio com grupos suplementares; `--fd` correto; fd não herdado errado; `PDEATHSIG` após troca de uid; `getppid` antes de armar; rotação de threads do pool; `kill -9` do daemon sem órfão; falha de `execve` com errno; recusa em daemon sem privilégio; root plugin.

### 5.6 Cripto: três superfícies, três decisões

| Superfície | Quem usa | Decisão recomendada |
|---|---|---|
| Assinatura de release (privada) | `zerodeck-release` (CI) | `zerodeck-sign` separado, offline, lê a chave de fd, libsodium estático (ISC) via `extern service` com 4 símbolos; vetores oficiais + os documentos assinados de teste atuais |
| Verificação de catálogo/descriptor (pública) | `zerodeckctl`, instalador, runtime | libsodium estático `crypto_sign_verify_detached` + verificação de membro pequeno — **ou** `std.crypto.ed25519` se a política aceitar cripto não auditada; recomendo libsodium pela paridade com `verify_strict` e por ser auditado |
| TLS de saída | fetch de plugin, catálogo, preview | mbedTLS 3 ou OpenSSL 3 estático atrás de `platform/network/tls_native`; `pkg/tls` bloqueado no grafo de produção; validar com servidor local, relógio e resolvedor simulados |

Licenças: Blood MIT; libsodium ISC; mbedTLS/OpenSSL Apache-2.0 — todas na allowlist atual do `deny.toml`, que passa a ser uma política de licenças em script (Blood não tem `cargo-deny`).

### 5.7 Lacunas do ZeroDeck que o PR deve fechar (e três que ele não deve tocar)

Fechar no mesmo PR:

1. Os cinco journals → kernel único + corpus compartilhado entre controlador e recuperador.
2. 23 sites de `CARGO_PKG_VERSION` → `VERSION` + constantes geradas.
3. `zerodeck-updater/src/main.rs` (6.251 linhas) e `zerodeck-server/src/lib.rs` (2.957) → portas e adaptadores por caso de uso (o momento mais barato para dividir é a própria portabilidade).
4. `ws/socket.rs` (450 linhas, 0 testes no arquivo) → máquina `ws_session` pura + testes sem socket.
5. Janela administrativa de 300 s/900 s e o TTL do plano → uma função pura + modelo em `verify` com fronteiras 299/300/301 e 899/900/901.
6. 16 arquivos de produção com ≥250 linhas e **nenhum** teste no arquivo (10.119 linhas, incluindo `installer.rs` 1.935, `stage.rs` 843, `archive.rs` 423, `request.rs` 348, `privilege.rs` 327, `safe_path.rs` 326) → cada um precisa de sucessor nomeado na tabela de paridade; vários ganham teste novo em vez de portado.
7. `AGENTS.md`, `CONTRIBUTING.md`, `justfile`, `Dockerfile`, `compose.yaml`, `.devcontainer`, `rustfmt.toml`, `deny.toml`, `rust-toolchain.toml` → contrato de repositório reescrito no mesmo PR (inclusive a tabela errada do `RELEASE.md`).
8. Mesma coisa para o que o plano anterior apontou: divergência 1 MiB vs leitura integral, capacidades no `docs/architecture/wire-protocol.md`, `Fs.write_atomic` → `write_durable`, `sd_notify`, tabela de assets.

Não tocar neste PR (registrar como débito):

- endurecimento da unit (`NoNewPrivileges`, `ProtectSystem`, `SystemCallFilter`): o daemon roda como root, mas misturar isso na migração tira a atribuição de causa. PR próprio depois.
- rootless (ADR 0009) e contrato de boot: já fora.
- cobertura instrumental nativa: fica como matriz de caminhos/transições até existir ferramenta.

---

## 6. Contratos: decisões fechadas

### 6.1 JSON — três políticas

1. **DTOs de RPC e persistência** (derivados, `@derive(std.Json)`): ordem de campos = ordem de declaração, emissão compacta, escapes iguais ao `serde_json`, floats idênticos (medido no código: `std/json/emit.blood` diz "as serde_json writes an f64"). Duplicatas: última vence. Campo desconhecido: recusar onde o `serde` original tem `deny_unknown_fields` (1 uso), ignorar no resto.
2. **Chave de deduplicação** (`scope, id, route, args`): o `serde_json` do ZeroDeck não usa `preserve_order`, então `Value` ordena chaves. Cópia exata da regra: parsear, normalizar (`1` inteiro, `1.0` e `1e0` → float no formato do `serde_json`, duplicata última vence), emitir com chaves ordenadas e sem espaços. Congelar em fixtures a tabela de igualdade dos casos sujos; **não** usar bytes crus do socket.
3. **Documentos assinados** (descriptor, manifesto, candidato): bytes originais, assinatura destacada, nenhuma reserialização antes de verificar. Igual ao plano anterior e incontestável.

Testes: `2^53−1`, `2^53`, `2^64−1`, negativos, expoente, `-0`, ausente, nulo, booleano vs número, argumento legado nomeado, erro com `traceback` opcional. Motor diferencial: oráculo Rust + consumidores TS/Python/Blood sobre as 22 fixtures.

### 6.2 Rotas e códigos (conferidos no código)

- HTTP: **18** padrões (rota `*` inclusive) — confere com o apêndice A do plano anterior.
- WS: **25** nomes (17 de loader/utilities/zerodeck + 8 administrativos) — confere. Códigos: `-1/0/1/2/3/4/5`; IPC `0/1/2/3`. Rota desconhecida falha fechada; 8 permissões de replay em lista positiva.
- UUID: `std.uuid` no lugar de `uuid`; semver: `pkg/semver` (validar Edição/beta e a tradução beta→Python).

### 6.3 Persistência e identidade

- Schemas não sobem por causa da linguagem: catálogo/trust/dados 1, update 2, journal de plugin 1, journal de host 1, restore 1/2.
- Toda escrita durável via `write_durable`/`save_atomic` com `SyncMode` explícito; diretório pai sincronizado; `mode 0600` onde é segredo (`open_mode_os`).
- Recusa de schema futuro sem sobrescrever; leitura por descritor com limite antes de validar; nome de arquivo inválido em UTF-8 tratado por `list_lossless`.

---

## 7. Execução em um único PR

### 7.1 Commits (um PR, 16 commits, cada um compilando e verde)

| # | Alteração | Prova para avançar |
|---|---|---|
| 01 | Congelar contratos: ADR 0023, inventário, fixtures, 44 TS como golden, artefatos R/M com hash, harness oráculo fora da árvore | Oráculo roda na base e as fixtures batem |
| 02 | Bootstrap Blood: `workspace.blood` (toolchain 0.0.22), 6 apps vazios, `check-graph`, allowlist de caps, política de licenças, job `blood` (não obrigatório ainda), Dockerfile com Clang + toolchain + cache, build offline e reproduzível | 6 binários em imagem limpa, `BLOOD_OFFLINE=1`, digests idênticos, relatório de `ldd` e piso glibc |
| 03 | **Spikes que decidem**: `spawn_c` (10 cenários privilegiados), `sd_notify`, TLS nativo (smoke), `ws_session` (16 MiB, fragmentação, quotas), leitor ZIP incremental | Qualquer spike que falhe → parar aqui, resolver no PR, não migrar o resto |
| 04 | Fatia vertical: daemon mínimo (`/healthz`, `/readyz`, `/ws`, `utilities/ping`, `zerodeck/health`, `loader/get_plugins`), store de replay, worker Python real pelo shim, iniciado pelo **controlador Rust** com prontidão completa | Caso do ID 41 (mutação bloqueada, prazo, desconexão, `FULL_SYNC`, ACK, indeterminado); `kill -9` sem órfão; encerramento em 12 s; RSS e `p95` |
| 05 | Codecs e contratos: DTOs derivados/gerados, 44 TS byte a byte, tabela de rotas, erros, números, `VERSION` | Zero diff nas 44 TS; corpus positivo e negativo; 2 execuções determinísticas |
| 06 | Plataforma: storage durável/OsPath, processos, rede com política por salto, arquivos, provedores; watcher, sinais, estatística de proc | 10 cenários privilegiados + inotify + fuzz `zip_extract`/`manifests` |
| 07 | Plugins: inventário, settings, file picker, instalação transacional com kernel de journal, rollback, adoção, política de saída | Interrupção em cada etapa + modo seguro + regressões #122/#124/#125 |
| 08 | Gateway completo: 18 rotas HTTP, `/methods` legado, `/fetch` com streaming e tradução de cabeçalhos, 25 rotas WS, ressincronização, máquina CEF + CDP | Frontend antigo e atual, 100 reinjeções, orçamento de `p95`, boot simulado |
| 09 | CLI e dashboard: subcomandos, flags, prompts, `--json`, `--offline`, completions, códigos 75/2, `pkg/tui` | Diferencial contra controlador Rust; PTY com Unicode e redimensionamento |
| 10 | Estado, journals, recuperador independente, backup/restore | Fixtures bidirecionais, corte entre cada gravação, recuperador sem controlador |
| 11 | Trust, canais, preview, seleção, staging, ativação (10 checkpoints), administração, controle de serviço | Checkpoints com relógio simulado e com processo real; autorização; rollback; trust monotônico; modelos `verify` |
| 12 | Instalação completa: instalador, bootstrap, repair, integração de usuário, boot, uninstall | Matriz R/M/B do plano anterior |
| 13 | Release tooling + `zerodeck-sign` isolado + `VERSION` no planejador | Dry-run e requests contra servidor simulado; drafts comparados; sem publicar nem usar chave real |
| 14 | Trocar CI, `justfile`, Docker, docs, `AGENTS.md`, `CONTRIBUTING.md`; job `rust` passa a rodar a verificação Blood | Clone limpo: `just ci` sem Cargo; fuzz; performance; matriz mista |
| 15 | Remover Rust (13 `Cargo.toml`, 2 `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml`) e caminhos duplos | `just ci` verde; 169 destinos conferidos; nenhum `.rs` próprio |
| 16 | Relatório final do SHA testado, com hashes, versões, matriz e lacunas | Aprovação pelo checklist do §8 |

### 7.2 Mecânica do PR único (o que o plano anterior não resolveu)

- **Título**: `refactor(core): migrate ZeroDeck runtime and release tooling to Blood` — passa no `pr-lint` (`refactor`), fica **fora** das notas de release (ainda mais com `!` se quiser marcar).
- **Merge**: `CONTRIBUTING.md` manda squash, e squash apaga os 16 commits. A proteção não exige histórico linear (`required_linear_history: false`). Decisão: **merge commit** nesta PR, com exceção registrada na ADR 0023; todos os commits com tipo `refactor(blood): ...` para não entrarem em notas de release; a tabela do §7.1 é a tabela de revisão do corpo do PR, com intervalo de SHA por bloco (`git range-diff` funciona porque tudo coexiste até o commit 15).
- **Checks obrigatórios**: `rust, deny, python, frontend, docker` com `strict: true`. Manter os cinco nomes; durante a PR o job `rust` roda a suíte Rust **e** a Blood (dois checkouts, artefato R/M de referência fora da árvore); o job `blood` nasce não obrigatório e só vira obrigatório no commit 14. `deny` passa a chamar o verificador de licenças Blood.
- **Rebase**: `strict` obriga a estar em dia com a `main`. Freeze de contratos durante a janela: qualquer PR que toque `crates/zerodeck-protocol`, `frontend/src/protocol` ou `deploy/update/tests/fixtures` entra na fila ou é rebaseado junto. Rebase semanal + reexecução do diferencial.
- **Tamanho**: ~600-700 arquivos, ~100 mil linhas removidas e ~110-140 mil adicionadas (o Blood é um pouco mais verboso: cláusulas `needs`/`fails`, erro explícito, conversões). Fica dentro dos limites de renderização do GitHub; arquivos grandes aparecem como "diff não renderizado" — revisão por `gh pr diff` e `range-diff`.
- **O que não entra**: nenhum segredo, nenhuma chave de teste além das já existentes, nenhum artefato de referência dentro do pacote final, nenhum `Cargo` no clone final.

### 7.3 Cronograma honesto

Não dou data antes de medir. Três medições viram estimativa:

1. **Tempo até o commit 04** (fatia vertical funcionando com controlador Rust) — é a medida real da dificuldade; o resto é volume.
2. **Custo por cenário no commit 10** — decide o cronograma de state/journal/recover.
3. **Quantidade de re-pins do compilador** durante a janela — cada um custa uma rodada de `blood pkg update` + suíte congelada.

Ordem de grandeza: 16 commits, sendo 03 o mais arriscado, 06-12 o mais volumoso (≈70% das linhas), 13 independente.

---

## 8. Critérios para autorizar o merge

- [ ] Todo arquivo Rust tem destino; todo teste anterior tem sucessor, inclusive os 19 ignorados e os testes da feature TS; os 4 alvos de fuzz têm corpus e replay nativo.
- [ ] Clone final constrói e testa sem Cargo, rustc, rustup, nem download implícito; 13+2+2+1 arquivos Rust removidos; política de licenças equivalente à do `deny.toml` em vigor.
- [ ] Os 5 executáveis de produto e a ferramenta de release são Blood; assinador separado e offline; nenhum `.rs` próprio, nenhum subprocesso escondido, nenhum binário de referência distribuído.
- [ ] 10 cenários privilegiados passam em Linux real; rotação de threads do pool não derruba worker; `kill -9` não deixa órfão nem zumbi.
- [ ] `ws_session` passa: 16 MiB, fragmentação, controle intercalado, cliente que para de ler, `TooManyPendingCalls`, ping de 30 s sob carga.
- [ ] 44 TS idênticos ao golden; corpus diferencial sem divergência não classificada; tabela de igualdade da chave de dedup congelada.
- [ ] Modelos `verify` provam: mutação não reexecutada por replay; trust não recua; janela de 300/900 s nas fronteiras; ACK remove só o concluído correspondente.
- [ ] `p95` de `/healthz` ≤ 150 ms, RSS ocioso ≤ 16 MiB, CPU ociosa ≤ 1%, QAM confirmado ≤ 2 s (simulado), painel ≤ 250 ms — medidos com `deploy/perf/measure.sh` adaptado a caminho de binário, em cinco lotes de 20 partidas, registrar amostras brutas.
- [ ] Matriz R/M/B aprovada, incluindo instalação interrompida antes e depois de trocar o recuperador; volta offline de preview.
- [ ] Nenhum caminho de produção com cripto não auditada; `pkg/tls` ausente do grafo de produção; libras nativas com licença, ABI, digest e origem registrados.
- [ ] `just ci` verde em clone limpo, com os cinco checks obrigatórios pelos mesmos nomes, sem relaxar critério.
- [ ] Relatório final com SHA da base e do candidato, versão do compilador, digests de imagens e pacotes, piso glibc, matriz de resultados, diferenças autorizadas e lacunas (inclusive Game Mode físico, que continua pendente).

**Condição de abandono** (não é fracasso, é controle de dano): se `spawn_c` não passar os cenários privilegiados em 3 dias de trabalho, ou se o re-pin quebrar mais de dois módulos e não houver versão fixável, o PR volta a rascunho, a `main` continua Rust, e a decisão volta para a mesa com o registro do que falhou. Um merge parcial não é opção.

---

## 9. Lacunas que este PR deixa abertas (registrar, não esconder)

1. Endurecimento da unit systemd e do processo (seccomp, `NoNewPrivileges`, `ProtectSystem`) — PR próprio.
2. Serviço sem privilégios (ADR 0009) — fora do escopo.
3. Cobertura por linha: sem equivalente ao `llvm-cov`; fica matriz de caminhos e transições.
4. Fuzzing nativo guiado por cobertura: `--fuzz` é VM; builds ASan/UBSan do binário nativo são o substituto parcial.
5. Validação física em Steam Deck/Game Mode: só CDP simulado, fixtures e navegador; nenhum relatório pode dizer "validado em Game Mode".
6. `pkg/tls` e `std.crypto` continuam não auditados; qualquer uso futuro exige nova análise.

---

## Apêndice A — O que foi executado (reproduzível)

```sh
# compilador (hash confere com o plano anterior)
curl -fsSL -o blood.tar.gz https://github.com/anomalyco/blood/releases/download/v0.0.22/blood-0.0.22-linux-x86_64.tar.gz
sha256sum blood.tar.gz   # f2189452575967f00d754e8a9c67dc6a915f9d8e8110b65514dcf52547e20b7b
PATH=$PWD:$PATH BLOOD_STD_STORE=$PWD/std-store blood --version   # blood 0.0.22 (#22a8a91f, store vintage #97d9c993)

blood new hello && cd hello && blood build && blood test   # 101.560 B, 1,9 MiB RSS, 2,1 s test
ldd hello                                                  # só libc.so.6
# servidor com rotas + JSON derivado + Mutex compartilhado (exemplo do README, + /healthz)
blood pkg add http --caps Clock,Fs,Net,Process,Random,Scheduler   # recusa até editar package.blood: caps explícitas
blood pkg lock && blood build                               # 24,97 s a frio, 855.928 B
# 200 GET /healthz com conexão nova: p50 0,36 ms, p95 1,31 ms, máx 5,31 ms; POST /notes -> 201 {"id":1,"text":"hi"}
# 1.024 sockets abertos: VmRSS 3.032 kB, Threads 1
# build em outro diretório: sha256 idêntico (5176da28...)
objdump -T notes | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1   # GLIBC_2.34
gh api repos/ygorsimoes/zerodeck/branches/main/protection         # required: rust,deny,python,frontend,docker (strict)
```

## Apêndice B — Mapa de capacidades por pacote (proposto)

| Pacote | caps | Por quê |
|---|---|---|
| `contracts/*` | `[]` | só dados e regras |
| `runtime/replay` | `[]` | máquina pura |
| `runtime/ws_session` | `[]` | máquina pura |
| `lifecycle/journal`, `admin`, `activation` (máquinas) | `[]` | decisão pura |
| `runtime/gateway` | `Net, Clock` | só transporte e prazos |
| `runtime/inventory` | `Fs, Clock` | descoberta e settings |
| `runtime/plugins`, `workers` | `Fs, Process, Clock, Net` | instalação e supervisão |
| `runtime/steam` | `Net, Clock` | CDP e máquina CEF |
| `lifecycle/trust` | `Fs, Clock` | piso monotônico |
| `lifecycle/generation`, `backup` | `Fs, Clock` | layout e árvores |
| `lifecycle/host` | `Fs, Process, Clock` | units, atalhos, serviço |
| `platform/storage`, `archives` | `Fs` | disco e formato |
| `platform/processes` | `Process` + `ffi` (`spawn_c`) | única superfície de filho |
| `platform/network` | `Net, Clock, Random` + `ffi` (`tls_native`) | política por salto |
| `platform/notify` | `Fs` (socket Unix) | `READY=1` |
| `terminal` | `Tty, Env` | dashboard |

## Apêndice C — Destino dos 169 arquivos

Vale a tabela do apêndice B do documento anterior sem alteração de destino, com três ajustes: `zerodeck-plugin-host/src/supervisor.rs` vai para `runtime/workers` + `platform/processes/spawn_c`; `zerodeck-updater/src/main.rs` é dividido em `apps/controller` + `lifecycle/*` conforme §6.1 do documento anterior; `zerodeck-server/src/ws/socket.rs` vai para `runtime/ws_session` (máquina) + `runtime/gateway/ws` (adaptador).
