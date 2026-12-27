# Blood 0.0.22 → 0.0.24 — plano da Fase 2

Estado da Fase 1 (este worktree): toolchain pinado em `0.0.24` (`workspace.blood`, `Dockerfile`,
`tools/blood/Dockerfile`), imagens `zerodeck-blood-dev:0.0.24` e
`zerodeck-blood-dev:0.0.24-verify` construídas localmente, sem tocar em `package.lock` nem em
fontes `.blood`.

Fatos verificados nesta sessão:

- Release upstream `v0.0.24` (2026-12-26), commit `41b020de0f8213cccfbd1d538d937ca0eb4b9c1a`;
  `blood-0.0.24-linux-x86_64.tar.gz` com SHA-256
  `e17a873659d8efbc8b772a50fdfda5d4caa34918f03d69b7bbc519028aceda94`, conferido com
  `sha256sum` e contra `SHA256SUMS.txt` do release.
- `docker run --rm zerodeck-blood-dev:0.0.24 blood --version` →
  `blood 0.0.24 (store vintage #e480e909)` (stage-1 sem `(#hash)`, como no release).
- A imagem única já inclui `git` (2.53.0) e agora inclui `share/migrations` em
  `/opt/blood/share/blood/migrations` (o tarball traz `to-0.0.24.blood`, `UPGRADE.md` e
  `api-diff.txt`). `zerodeck-blood-dev:0.0.24-verify` é um alias/tag da mesma imagem; o cache de
  `pkg/verify` vem do volume do host, não da imagem.

## (a) Sequência de migração partindo de 0.0.22

O tarball 0.0.24 traz somente `releases/migrations/to-0.0.24.blood` (135 regras: 57 `.Rename`,
78 `.Note`); não existe `to-0.0.23.blood` no bundle e o release 0.0.23 não publicou migrations.
`blood rewrite --to 0.0.24 --from 0.0.22` aceita `0.0.22` diretamente e seleciona o intervalo
`(0.0.22, 0.0.24]` (testado em cópia isolada em `/var/tmp`); **não é necessária uma etapa
`--to 0.0.23`**. O `--from 0.0.23` do `UPGRADE.md` é apenas a forma genérica do release anterior.

`blood pkg update` precisa vir antes: sem ele o rewrite falha em
`package.lock: 'http' exceeds its package.blood edge: the ref pin (expected refs/tags/v0.0.24 ...;
run blood pkg update)`. Sequência exata (rede habilitada só nesta etapa, imagem
`zerodeck-blood-dev:0.0.24-verify`):

```sh
docker run --rm --user 0:0 \
  -v "$PWD":/workspace \
  -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace \
  zerodeck-blood-dev:0.0.24-verify sh -lc '
    export PATH=/opt/blood/bin:$PATH
    export BLOOD_TOOLCHAIN=local
    blood pkg update
    blood pkg fetch
    blood rewrite --to 0.0.24 --from 0.0.22
    blood rewrite --to 0.0.24 --from 0.0.22 --apply --allow-dirty
  '
```

Notas sobre os comandos:

- `BLOOD_TOOLCHAIN=local` não é obrigatório neste repo depois do bump de `workspace.blood` para
  0.0.24, mas mantém o comando idêntico ao guia upstream e evita rejeição de pin antigo se for
  rodado num checkout ainda em 0.0.22.
- `--allow-dirty` é obrigatório porque `blood pkg update` altera `package.lock` antes do rewrite
  (`--apply` recusa árvore suja sem ele).
- `blood rewrite --to ... --list` é inválido (`--list` não combina com `--to`/`--from`); para ver
  as regras, leia `/opt/blood/share/blood/migrations/to-0.0.24.blood`.
- O dry-run foi executado em cópia `/var/tmp` com `package.lock` atualizado: RC=0,
  **0 arquivos seriam alterados, 359 notas** (todas heurísticas de receiver dot-call; ver §2). O
  rewrite também tentaria atualizar o pin de `workspace.blood` se ele não estivesse em 0.0.24.
- `blood pkg update` em 0.0.24 a partir do lock 0.0.22: atualiza `http`, `schedule`, `tls`,
  `tls.io`, `verify` de `0d07ddcf8972` para `41b020de0f82` (novos hashes blake3) e **adiciona
  `html`** (`pkg/html`, `41b020de0f82`, `blake3:e81883eccacc6e33d32738ae484c0ca77c5849687976d7fe8bc678f8ce5fa0f7`)
  porque `pkg/http` passou a depender de `pkg/html`.
- Depois do `pkg update`, atualize `package-licenses.json` com os 6 entries (5 commits/hashes
  novos + `html` com licença `MIT`); sem isso `tools/check-license.sh` falha com 11 problemas
  (divergências de commit/hash e licença ausente para `html`).
- `blood pkg fetch` depois do update é necessário para os recibos de proveniência que
  `tools/check-graph.sh` usa via `blood map` (`missing or invalid package provenance receipt for
  html; run blood pkg fetch` sem ele). Com fetch, `check-graph.sh` passou `ok (43 pacotes)` na
  cópia de teste.

## (b) Quebras 0.0.23 + 0.0.24 aplicáveis a este codebase

Contagem em `apps/`, `packages/` e `tools/` (`*.blood`; 390 arquivos = 43 `package.blood` + 347
fontes), salvo indicação:

| Categoria / API | Atinge? | Contagem e exemplo |
|---|---:|---|
| `std.sys.IoKind.NotPermitted` exaustivo | **Sim (3 matches)** | `apps/controller/state_store.blood:46-59` (`StoreError.message`), `packages/lifecycle/host_fs/fs_ops.blood:9-22` (`io_detail`), `packages/platform/storage/safe_path.blood:54-67` (`io_error_detail`). `IoKind` no total: 31 linhas/13 arquivos; matches com `_` em `packages/runtime/cef_cdp/transport.blood:120,176` e `packages/runtime/gateway_fetch/fetch_client.blood:262` não quebram. |
| `http.RequestError.PrivateAddress` | Não | 0 usos de `http.RequestError`. |
| `http.Pool` removido | Não no código | 0 usos literais de `http.Pool`. O rewrite emite **321 notas heurísticas** sobre `.close`/`.clear`/`.send` (235 em 43 arquivos, 69 em 28, 17 em 12) que são falsos positivos de métodos próprios (`Conn.close`, coleções, etc.). |
| `http.FetchRequest`/`Fetch*` removidos | Não no código | 0 usos de `http.FetchRequest`/`FetchError`/`FetchBody`/`FetchReply`. O tipo próprio `PendingFetchRequest` em `packages/runtime/gateway_http/server.blood:167` (15 linhas nesse arquivo) não é `http.FetchRequest`. |
| `http.TraceContext`/`otel.*` | Não no código | 0 usos literais; o rewrite gera **38 notas** (19 de `http.TraceContext` + 19 de `.format`) em `apps/recover/main.blood:32`, `apps/signer/main.blood:41,79,84,97,108` e `apps/signer/signer_tests.blood` por causa de `err.format()` — falsos positivos. Sem `otel.`. |
| `pkg/http` → `pkg/html` (`SafeHtml`/`HtmlBuf`) | Indireto | 0 usos de `http.SafeHtml`/`http.HtmlBuf`. Afeta `package.lock` (novo `html`) e `package-licenses.json`; `gateway_fetch`/`gateway_http` continuam compilando e `check-graph` passa após `pkg fetch`. |
| `mermaid.*` | Não | 0 em `.blood` (só fence em `docs/architecture/threat-model.md:47`). |
| `ui.engine.Role` / `ui.InputAction` | Não | 0 usos. |
| `binfmt.IsaKind` | Não | 0 usos. |
| `pkg/motion` / `pkg/color` / `pkg/gpu`, `ui.motion`, `ui.render_plan`, `srgb_u8_to_linear` | Não | 0 usos de qualquer símbolo das regras `ui.motion*`/`ui.render_plan*`/`srgb_u8_to_linear`; nenhum `Dep` para `motion`/`color`/`gpu`. |
| `std.tasks.Tasks` restrito | Potencial (2 sites) | `apps/daemon/vertical_slice_tests.blood:1260` e `packages/runtime/gateway_fetch/fetch_tests.blood:114` declaram `needs { ..., std.tasks.Tasks }` para `fork` + `Task.join_ok`. `blood test --engine native packages/runtime/gateway_fetch` passou 7/7 na cópia de teste; `std.tasks.PoolTasks` (56 linhas/14 arquivos) é provider e não foi restringido. |
| `@derive` externo com `needs` | Não | 511 linhas/119 arquivos, apenas derives builtin/`std` (`Eq`, `Copy`, `Show`, `Hash`, `std.Json`, `std.Eq`, `std.Show`); nenhum derive externo. |
| Ownership de parte linear / `.clone()` / slice read-only | Potencial (não bloqueou `check`) | `view_of_mut`: 0 usos; `.clone()`: 17.886 ocorrências em 288 arquivos; `.view_of()`: 1.379 em 160; `get_view`: 396 em 64. Nenhum erro de ownership após corrigir os 3 matches de `IoKind`; a suíte completa/builds ainda devem ser exercitados na Fase 2. Lembre do workaround de `view_escapes` (#8021): em loop, ligue o temporário com `let` antes do `?`. |
| `blood-lint.json` / `lint --json` | Não (config ausente) | 0 arquivos `blood-lint.json`; nada parseia `blood lint --json` no repo. Observação: `blood lint` no 0.0.24 emite 12.597 findings (warnings/advice de estilo, exit 1) na cópia de teste; `_blood-lint` do justfile não roda `blood lint` (roda check/graph/license/version). |
| `namespace` ausente em arquivo de pacote externo | Não | 0 dos 347 fontes `.blood` sem `namespace` (todos têm exatamente um); os 43 `package.blood` são manifests e não levam `namespace`. |
| Enums novos (`http.RequestError`, `mermaid`, `ui.*`, `binfmt` etc.) | Só `IoKind` | Os demais enums citados não são usados; os únicos matches exaustivos são os 3 de `IoKind` acima. |
| Cache/`--frozen`/pin mínimo | Operacional | Nenhum uso de `blood --frozen` no repo (só `pnpm --frozen-lockfile`, outro tool). `OLDEST_CHECKOUT_PIN` observado no binário 0.0.24 é **0.0.24** (o erro recusa pin 0.0.22; o release 0.0.23 dizia 0.0.23); pin já atualizado na Fase 1. |

Resultado do teste em cópia isolada (depois de `blood pkg update` + adicionar `.NotPermitted` nos
3 matches): `blood check` → `ok: check`; `BLOOD_OFFLINE=1 blood pkg fetch` →
`pkg: 6 verified dependencies`; `tools/check-graph.sh` → `ok (43 pacotes)`;
`tools/check-version.sh` → `ok (0.1.7)`; `blood test --engine native packages/runtime/gateway_fetch`
→ 7/7; `blood test --engine native packages/runtime/ws_session` → 20/20. `blood build` dos 7 apps
e a suíte nativa completa ficam para a Fase 2.

## (c) Comandos Docker para a Fase 2

Defina `WT` = caminho absoluto do worktree da Fase 2 (no servidor deste worker os worktrees ficam
sob `/root/orca/workspaces/zerodeck/`). O cache do host é `/root/.cache/blood` (já contém `v1/`
com os pacotes 0.0.24 populados pela sonda desta sessão).

Bootstrap online (uma vez, para `pkg update`/`fetch` atualizar `package.lock` e o cache):

```sh
WT=/root/orca/workspaces/zerodeck/<worktree-fase-2>
docker run --rm --user 0:0 \
  -v "$WT":/workspace \
  -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace \
  zerodeck-blood-dev:0.0.24-verify sh -lc '
    export PATH=/opt/blood/bin:$PATH
    blood pkg update
    blood pkg fetch
    blood rewrite --to 0.0.24 --from 0.0.22 --apply --allow-dirty
  '
```

Depois, verificações offline exatamente como pedido (cache `/root/.cache/blood`, `--user 0:0`,
`BLOOD_OFFLINE=1`, `PATH=/opt/blood/bin:$PATH`):

```sh
WT=/root/orca/workspaces/zerodeck/<worktree-fase-2>
docker run --rm --user 0:0 \
  -v "$WT":/workspace \
  -v /root/.cache/blood:/root/.cache/blood \
  -w /workspace \
  zerodeck-blood-dev:0.0.24-verify sh -lc '
    export PATH=/opt/blood/bin:$PATH
    export BLOOD_OFFLINE=1
    blood pkg fetch
    blood check
    blood test --engine native
  '
```

Se o cache do host não tiver sido populado ainda, `BLOOD_OFFLINE=1 blood pkg fetch` falha até
rodar o bootstrap online acima (ou `blood pkg fetch` sem offline). Para testar um pacote isolado:
`blood test --engine native packages/runtime/ws_session` (20/20 na sonda).

## (d) Pegadinhas observadas

1. **Migrations ausentes na imagem antiga do Dockerfile.** O `tools/blood/Dockerfile` copiava só
   `blood` e `std-store`; o binário 0.0.24 procura `share/migrations` e falhava com
   `rewrite: no bundled migrations directory found (looked at /opt/blood/bin/share/migrations,
   /opt/blood/bin/../share/blood/migrations)`. Corrigido nesta Fase 1 copiando o tarball para
   `/opt/blood/share/blood/migrations` (mesma mudança no `blood` stage do `Dockerfile` raiz);
   refaça o build da imagem se partir de um checkout anterior.
2. **`blood pkg update` é pré-requisito do rewrite.** O erro é bloqueante e cita explicitamente o
   pin `refs/tags/v0.0.24` esperado para toolchain 0.0.24. Rode `blood pkg fetch` em seguida para
   os recibos do `check-graph.sh`.
3. **`--allow-dirty` obrigatório** no `rewrite --apply` depois do `pkg update` (o lock fica sujo).
4. **`package.lock` ganha `html`** e muda todos os hashes/commits; `package-licenses.json` precisa
   ser atualizado para 6 pacotes ou `tools/check-license.sh` quebra. Não edite o lock na Fase 1.
5. **Cache mudou de layout (0.0.23/0.0.24).** O workspace cache saiu de `.blood/` para
   `$BLOOD_CACHE_DIR` (default `$HOME/.cache/blood`): `v1/ws/<key>/f37/` (CACHE_FORMAT 37) e
   `v1/pkgs/` para pacotes + recibos. O cache antigo plano (`<hash>/...`) em `/root/.cache/blood`
   coexistiu sem problema; não apague o `v1/pkgs/`/`v1/ws/` entre execuções. O diretório `.blood/`
   do checkout não é mais cache do compilador; só `.blood/bin/` continua usado pelo justfile.
   No container `--user 0:0` o cache é `/root/.cache/blood` (não `/home/dev/.cache/blood`).
6. **`--frozen` agora é `--locked` + `--offline` com cache ativo** (`--read-only-store` é a opção
   para store somente leitura). O repo não usa `blood --frozen`; não introduza `--frozen` esperando
   o comportamento antigo.
7. **`blood --version` do stage-1 não imprime `(#hash)`** — só `blood 0.0.24 (store vintage
   #e480e909)`. Scripts/notas que façam parse de `(#hash)` precisam ser revistos; não há parser de
   versão do Blood no código atual.
8. **Rewrite a partir de 0.0.22 funciona, mas as 359 notas são heurísticas.** Não aplique
   renomeações de `.close/.clear/.send/.format` baseadas nelas sem conferir o tipo; o dry-run
   confirmou 0 arquivos alterados. A única mudança de fonte realmente exigida pelo `check` são os
   3 matches exaustivos de `IoKind`.
9. **`blood lint` não é gate no `_blood-lint`** e o 0.0.24 tem novos warnings/advice (ex.:
   `needless_clone`, `unused_needs`, `silent_catch`). Se rodar `blood lint --json`, o formato mudou
   para `schema_version: 1` + `findings`; não há `blood-lint.json`.
10. **`view_escapes` (#8021):** regressão conhecida em loop com `?` temporário; workaround
    `let x = expr?` antes de consumir. Se a suíte acusar isso na Fase 2, aplique o workaround em
    vez de desabilitar o teste.
11. **Local vendored `pkg/*`:** o rewrite 0.0.24 não reescreve pacotes locais sem `package.lock`;
    aqui os deps são `source: .Blood` travados no lock, então não se aplica.

## Sobras deliberadas de 0.0.22 (não atualizadas nesta fase)

Mantidas por serem históricas/imutáveis, comentários de época, lock a migrar na Fase 2 ou fontes
`.blood` que a Fase 1 não pode editar:

- `package.lock` (2): refs `refs/tags/v0.0.22` de `http` e `verify` — a Fase 2 roda `blood pkg update`.
- Comentários em fontes `.blood` (9): `apps/installer/main.blood:105`,
  `packages/platform/archives/package.blood:4`, `packages/platform/notify/package.blood:3`,
  `packages/platform/storage/durable.blood:3,49`, `packages/runtime/gateway_fetch/package.blood:3`,
  `packages/runtime/gateway_fetch/fetch_proxy.blood:3`,
  `packages/runtime/gateway_http/package.blood:6`, `packages/runtime/replay/dedup_key.blood:26`.
- Documentação histórica da migração Rust→Blood: `docs/migration/*` (59 linhas em 10 arquivos:
  `blood-idioms.md`, `ci-status.md`, `docs-audit.md`, `final-report.md`, `layout.md`,
  `perf-review.md`, `rust-removal.md`, `test-inventory.md`, `vertical-slice.md`,
  `zerodeck-blood-analysis.md`), `docs/README.md` (2), `docs/architecture/adr/0023-...md` (2),
  `docs/architecture/adr/README.md` (1).
- Notas históricas datadas (além deste documento): `notes/` (50 linhas em `blood-brief.md`, `blood-review-runtime-1.md`,
  `blood-review-wave2.md`, `brand-surface.md`, `chip-review-2026-12-25.md`,
  `deep-review-final.md`, `ux-audit.md`, `validation-*.md`, `wave3-review-response.md`,
  `wave4-review-response.md`).
- Este próprio documento (`notes/blood-0.0.24-upgrade.md`): cita 0.0.22 como origem da migração,
  em `--from 0.0.22` e nas contagens.
