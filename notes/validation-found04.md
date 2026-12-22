# Validação independente — achado 04 (P0): restauração mistura dados de momentos diferentes

- **Data:** 2026-12-22
- **Base:** commit `13fa000` (`feat(tui): add ratatui terminal dashboard and port release scripts to Rust (#117)`)
- **Ambiente:** exclusivamente Docker (`docker compose --profile dev run --rm --no-deps -T dev ...`), imagem `dev` fixada, Rust `1.100.0`; nenhum `cargo`/`cc` executado no host.
- **Modo de trabalho:** nenhuma alteração em código de produção. Injeção determinística de falhas por `LD_PRELOAD` (`crates/zerodeck-updater/tests/fixtures/found04_fault.c`) contra o binário real `zerodeckctl`, para reproduzir erros de `readdir64`, `rename` e queda abrupta do processo sem tocar em `backup.rs`.
- **Critério de correção:** ADR `docs/architecture/adr/0004-backup-and-restore.md:10-17` — *"Restoring replaces whole trees; it is not a merge."*

## 1. Veredito consolidado

| Sub-achado | Código | Veredito | Prova de execução |
| --- | --- | --- | --- |
| F04-01: `data/` existente e vazio no backup; arquivo posterior sobrevive à restauração (`roots=settings`) | `backup.rs:98-116`, `176-187` | **CONFIRMADO** | CLI real: `restored: roots=settings`, `data/later.bin` preservado e `settings` revertido |
| F04-02: manifesto não distingue raiz ausente / vazia / com conteúdo; combinações da matriz violam substituição integral | `backup.rs:74-81`, `98-116`, `176-187` | **CONFIRMADO** | matriz 3×3 por raiz: **8/18** combinações falham |
| F04-03: enumeração descarta erros de leitura de entradas (`filter_map(Result::ok)`) | `backup.rs:224-232` | **CONFIRMADO** | EIO injetado em `readdir64 #4`: `backup` sai com `exit 0`, grava arquivo truncado com SHA-256 válido |
| F04-04: troca por raiz remove cópia anterior antes de concluir a segunda troca; falha deixa estado misto | `backup.rs:176-184`, `468-499` | **CONFIRMADO** | EIO no `rename #3`: `settings="BACKUP-SETTINGS"`, `data="CURRENT-DATA"`, `.settings.previous-*` já apagado |
| F04-05: queda do processo e nova execução | `backup.rs:165-171`, `468-499` | **CONFIRMADO** | `_exit(137)` entre trocas deixa `.restore-staging-*` órfão após o rerun; com `data/` vazio o rerun ainda reporta `roots=settings` e mantém o arquivo posterior |
| F04-06 (risco adicional): `manifest.roots` é ignorado pela restauração | `backup.rs:323-326`, `354-381` | **CONFIRMADO** | arquivo com `roots:["settings"]` e entrada `data/state.bin` troca `data` mesmo assim |
| F04-07 (risco adicional): limpeza da cópia anterior assume diretório | `backup.rs:480`, `496-498` | **PARCIAL** | symlink para diretório: sem órfão; arquivo regular: deixa `.data.previous-<uuid>` órfão |
| F04-08 (risco adicional): durabilidade do manifesto/arquivo e das trocas (sem `fsync` de diretório) | `backup.rs:126-134`, `469-499` | **PARCIAL** | traço de `fsync`: 1 chamada no backup (arquivo parcial), 0 chamadas na restauração; sem simulação de queda de energia |

**Veredito global do achado 04: CONFIRMADO (P0).** Todas as alegações centrais foram reproduzidas com execução real; os dois itens marcados PARCIAL são riscos adicionais cuja manifestação foi observada apenas em parte (F04-07) ou por análise estática + traço de syscalls sem perda de energia (F04-08).

## 2. Evidência por sub-achado

### F04-01 — Cenário principal: mistura de snapshots e `roots=settings`

**Código:**
- `crates/zerodeck-updater/src/backup.rs:74-81` — manifesto fixo `roots: ["settings", "data"]` (`BACKUP_ROOTS` em `:28`), independentemente do estado real das raízes.
- `crates/zerodeck-updater/src/backup.rs:98-116` — para cada raiz, `append_tree` só é chamada se `symlink_metadata` retornar diretório; `NotFound` é ignorado (`:111`); `append_tree` (`:218-232`) nunca emite entrada para o diretório-raiz em si, apenas para seus filhos. Logo um `data/` existente e vazio e um `data/` ausente produzem **arquivos idênticos em conteúdo de entradas**.
- `crates/zerodeck-updater/src/backup.rs:176-187` — a restauração decide quais raízes trocar por `if !staged.is_dir() { continue; }`, ou seja, pela presença de entradas extraídas, e não pelo manifesto.
- `crates/zerodeck-updater/src/main.rs:5146-5147` — imprime `restored: roots={}` com `outcome.replaced`.

**Execução real (CLI `zerodeckctl`, stub `systemctl` com exit 3):**

```text
=== backup with data/ present and truly empty ===
backup: path=/tmp/f04.CR3V8D/b.tar.gz sha256=b65b5102c2f7208d9b5acd5356527aa312293cdf3d1057dc586cd386a34383c5 bytes=253
=== archive entries ===
-rw-r--r-- 0/0             132 2026-12-22 16:25 manifest.json
-rw-r--r-- 0/0              22 1970-01-01 00:00 settings/loader.json
=== manifest.json ===
{
  "schema": 1,
  "created_unix": 1797956742,
  "source": "/tmp/f04.CR3V8D/homebrew",
  "roots": [
    "settings",
    "data"
  ]
}
=== mutate settings and add later data file ===
=== restore ===
restored: roots=settings
=== resulting files ===
data
data/later.bin
settings
settings/loader.json
=== settings/loader.json ===
{"pluginOrder":["a"]}
=== data/later.bin ===
NEWER-DATA-AFTER-BACKUP
```

O manifesto afirma `roots: ["settings", "data"]`, mas o arquivo não contém nenhuma entrada `data/`, e a restauração reporta `roots=settings`, recuperando `settings` de `t0` e mantendo `data/later.bin` de `t1`. Violação direta de `docs/architecture/adr/0004-backup-and-restore.md:17`.

**Teste de regressão:** `found04_01_empty_data_root_is_not_restored_and_later_data_survives` (falha antes da correção):

```text
ADR 0004 requires whole-tree replacement: observed stdout="restored: roots=settings", archive entries=["manifest.json", "settings/loader.json"], settings="{\"pluginOrder\":[\"earlier\"]}", data/later.bin exists=true
```

### F04-02 — Matriz ausente / vazia / com conteúdo (ambas as raízes)

**Código:** `backup.rs:74-81`, `:98-116`, `:176-187` (mesmos pontos acima). O estado `Absent` e o estado `Empty` são indiscerníveis no arquivo; `Empty` e `Populated` com `data` posterior são tratados como "raiz não presente no backup".

**Execução real:** `found04_02_absent_empty_populated_matrix_for_both_roots` (3 estados no backup × 3 estados no momento do restore × 2 raízes = 18 combinações; a raiz oposta é sempre populada para isolar o efeito):

```text
8/18 combinations violate whole-tree replacement:
settings: backup=Absent current=Empty => replaced=["data"] target_files=[] target_state_ok=false other_root_preserved=true
settings: backup=Absent current=Populated => replaced=["data"] target_files=["marker.txt", "sub/nested.txt"] target_state_ok=false other_root_preserved=true
settings: backup=Empty current=Absent => replaced=["data"] target_files=[] target_state_ok=false other_root_preserved=true
settings: backup=Empty current=Populated => replaced=["data"] target_files=["marker.txt", "sub/nested.txt"] target_state_ok=false other_root_preserved=true
data: backup=Absent current=Empty => replaced=["settings"] target_files=[] target_state_ok=false other_root_preserved=true
data: backup=Absent current=Populated => replaced=["settings"] target_files=["marker.txt", "sub/nested.txt"] target_state_ok=false other_root_preserved=true
data: backup=Empty current=Absent => replaced=["settings"] target_files=[] target_state_ok=false other_root_preserved=true
data: backup=Empty current=Populated => replaced=["settings"] target_files=["marker.txt", "sub/nested.txt"] target_state_ok=false other_root_preserved=true
```

Em todos os 8 casos a raiz afetada não é restaurada (nem removida, nem esvaziada), enquanto a outra raiz é preservada corretamente. Nota sobre a semântica esperada adotada no teste: `Absent` ⇒ diretório ausente após restore; `Empty` ⇒ diretório existente e vazio; `Populated` ⇒ árvore exata do backup. Qualquer semântica de "substituição integral" que não preserve o estado da raiz no backup reprova os mesmos 8 casos.

### F04-03 — Erros de enumeração de entradas descartados

**Código:** `crates/zerodeck-updater/src/backup.rs:224-232`:

```rust
let entries = fs::read_dir(dir).map_err(|source| UpdateError::Io { ... })?;
let mut paths: Vec<PathBuf> = entries
    .filter_map(Result::ok)
    .map(|entry| entry.path())
    .collect();
```

`read_dir` propaga erro de abertura, mas o iterator `ReadDir` pode retornar `Err` por entrada; `filter_map(Result::ok)` descarta esses erros silenciosamente, produzindo um backup incompleto com digest SHA-256 válido. (Mesmo padrão em `chown_tree`, `backup.rs:512`.)

**Execução real:** shim `LD_PRELOAD` devolve `EIO` na 4ª chamada a `readdir64` do processo `zerodeckctl backup`, com `settings/{a,b,c}.txt` e `data/d.txt` em disco.

```text
a read_dir EIO must abort the backup: exit=exit status: 0, stdout="backup: path=/tmp/zerodeck-found04-readdir-be02b541-9faa-43eb-84e9-66c158999dc0/backup.tar.gz sha256=efb03856487966bbef7dcd90fd3a24e194b911aec40d9b282e5f55bf7551cb2f bytes=307", stderr="F04 EIO on readdir64 #4", archive_exists=true, archived=Some(["manifest.json", "settings/b.txt", "settings/c.txt", "data/d.txt"]), on-disk settings=["c.txt", "b.txt", "a.txt"]
```

O backup terminou com `exit 0`, omitiu `settings/a.txt`, publicou o arquivo e imprimiu o SHA-256 do arquivo truncado — fail-open, sem qualquer aviso.

### F04-04 — Falha depois da primeira troca: estado misto e perda da cópia anterior

**Código:** `crates/zerodeck-updater/src/backup.rs:176-184` (laço fixo `["settings", "data"]`, sem transação conjunta) e `:468-499`:

```rust
if existed {
    fs::rename(target, &backup)...?;
}
if let Err(source) = fs::rename(staged, target) {
    if existed {
        let _ = fs::rename(&backup, target);   // rollback ignorado, só desta raiz
    }
    return Err(UpdateError::Io { ... });
}
if existed {
    let _ = fs::remove_dir_all(&backup);       // apaga antes da segunda raiz
}
```

**Execução real:** shim injeta `EIO` no 3º `rename` (`data -> .data.previous-*`), após `settings` já ter sido trocado e sua cópia anterior apagada:

```text
a failed restore left a mixed tree: exit=exit status: 1, stderr="F04 EIO on rename #3: /tmp/zerodeck-found04-swapfail-7c2098bc-1fdd-4bec-ac7b-a5e460fe93d7/homebrew/data -> /tmp/zerodeck-found04-swapfail-7c2098bc-1fdd-4bec-ac7b-a5e460fe93d7/homebrew/.data.previous-c7ab13c6-f40e-49b6-b379-52b8d5ddce60\nzerodeckctl: filesystem error at `/tmp/zerodeck-found04-swapfail-7c2098bc-1fdd-4bec-ac7b-a5e460fe93d7/homebrew/data`: Input/output error (os error 5)", settings="BACKUP-SETTINGS", data="CURRENT-DATA", retained .settings.previous-*=[]
```

A operação falhou, mas deixou `settings` do backup e `data` do estado corrente, **sem** cópia anterior de `settings` para desfazer a primeira troca.

### F04-05 — Queda do processo e nova execução

**Código:** `backup.rs:165-171` cria `.restore-staging-<uuid>` dentro do próprio `homebrew`; `StagingGuard` (`:571-577`) só limpa em `Drop`, que não roda em `SIGKILL`/`_exit`. Não há recuperação de staging órfão nem journal de restauração.

**Execução real — caso A (duas raízes no arquivo, crash antes da 2ª troca, depois rerun normal):**

```text
crash + rerun left orphan staging or mixed state: crash stderr="F04 crash before rename #3: /tmp/zerodeck-found04-crash-e02a2dc1-4c2e-4490-a986-78e39bab0475/homebrew/data -> /tmp/zerodeck-found04-crash-e02a2dc1-4c2e-4490-a986-78e39bab0475/homebrew/.data.previous-698c7ea4-3b97-406e-8018-d6dc1f4861ac", rerun stdout="restored: roots=data,settings", settings="BACKUP-SETTINGS", data="BACKUP-DATA", orphan staging after crash=[".restore-staging-7d5a4801-1b44-4bc9-855f-e9c326fe0d4e"], orphan staging after rerun=[".restore-staging-7d5a4801-1b44-4bc9-855f-e9c326fe0d4e"]
```

O rerun terminou os dados corretamente, mas o diretório de staging do processo morto permanece em `homebrew` indefinidamente (e o `settings` anterior já havia sido apagado antes do crash).

**Execução real — caso B (`data/` vazio no backup, crash, depois rerun normal):**

```text
crash + rerun with empty data/ mixed snapshots: crash stderr="F04 crash before rename #2: /tmp/zerodeck-found04-crash-empty-b39dc8e4-82d2-4b46-ae65-2b74fa2ce86c/homebrew/.restore-staging-4bfc31ba-2c9e-4c37-a43c-b08ad611fc41/settings -> /tmp/zerodeck-found04-crash-empty-b39dc8e4-82d2-4b46-ae65-2b74fa2ce86c/homebrew/settings", rerun stdout="restored: roots=settings", settings="BACKUP-SETTINGS", data/later.bin exists=true, orphan staging=[".restore-staging-4bfc31ba-2c9e-4c37-a43c-b08ad611fc41"]
```

Mesmo após uma nova execução bem-sucedida, a ambiguidade do manifesto v1 persiste: `roots=settings`, mistura de momentos e staging órfão.

### F04-06 — `manifest.roots` não é autoritativo (risco adicional)

**Código:** `backup.rs:323-326` chama `read_manifest` e **descarta** o valor; `read_manifest` (`:354-381`) valida apenas `schema`, não usa `roots` nem registro de presença/estado das raízes. `BACKUP_SCHEMA = 1` (`:23`) não versiona o estado das raízes.

**Execução real:** arquivo artesanal com `manifest.json = {"schema":1,...,"roots":["settings"]}` e entrada `data/state.bin`, restaurado sobre `data/state.bin="CURRENT-DATA"`:

```text
restore ignored manifest.roots=["settings"] and swapped data anyway: replaced=["data"], data="ARCHIVE-DATA"
```

Implicação para a correção proposta: **só versionar o manifesto não basta** — a restauração precisa consultar o manifesto para determinar o conjunto e o estado final de cada raiz, caso contrário o campo permanecerá decorativo.

## 3. Testes criados

Todos em arquivos de teste (nenhum código de produção alterado):

| Arquivo | Conteúdo |
| --- | --- |
| `crates/zerodeck-updater/tests/backup_found04.rs` | 8 testes de regressão (F04-01 a F04-08), todos com asserções da semântica desejada; **todos falham na base não corrigida**, imprimindo o comportamento real observado |
| `crates/zerodeck-updater/tests/fixtures/found04_fault.c` | shim `LD_PRELOAD` com modos `readdir_fail_nth`, `rename_fail_nth`, `rename_exit_nth`, `fsync_trace`; compilado em tempo de teste com `cc` no contêiner `dev` |

Comando executado (Docker):

```bash
docker compose --profile dev run --rm --no-deps -T dev \
  cargo test --locked -p zerodeck-updater --test backup_found04 -- --nocapture
```

Saída final (resumo):

```text
running 8 tests
...
test result: FAILED. 0 passed; 8 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.87s
```

Verificações de qualidade dos arquivos de teste e do workspace:

```text
$ cargo fmt --all --check && cargo clippy --locked -p zerodeck-updater --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.01s

$ cargo test --workspace --locked --no-fail-fast
# todos os suites existentes passam; única falha: os 8 testes de regressão INTENCIONALMENTE vermelhos
test result: FAILED. 0 passed; 8 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.27s
```

Consequência esperada: `just check` permanece vermelho **exclusivamente** por estes 8 testes de regressão até que a correção do achado 04 seja aplicada; formatação, clippy e todos os demais testes do workspace passam.

## 4. Riscos adicionais que a revisão não viu

1. **Durabilidade do manifesto e das trocas (F04-08):** `create_backup` chama `sync_all()` no arquivo temporário (`DigestFile::finish`, `backup.rs:548-555`), mas `fs::rename(&partial, output)` (`:131`) não é seguido de `fsync` no diretório pai; `swap_tree` (`:469-499`) também não faz `fsync` de `homebrew`. Traço real com o shim `fsync_trace`:

   ```text
   === fsync trace: backup ===
   F04 fsync(fd=9)
   backup: path=/tmp/f04fsync.byoPpI/b.tar.gz sha256=... bytes=260
   === fsync trace: restore ===
   restored: roots=data,settings
   ```

   Uma chamada de `fsync` no backup (conteúdo do arquivo), zero na restauração. O SHA-256 impresso pode ser aceito por um chamador enquanto a entrada do diretório que publica o arquivo/manifesto ainda não sobreviveu a uma queda de energia; o mesmo vale para a publicação das raízes trocadas. A correção proposta deve incluir `fsync` de diretório antes de considerar a troca confirmada em disco (conforme `AGENTS.md` §4, `atomic_write`), não apenas `sync_all()` do arquivo.

2. **Simetria do `rename` e limpeza da cópia anterior (F04-07):** em `swap_tree:487-490` o rollback `fs::rename(&backup, target)` tem seu resultado descartado (`let _`). Se o rollback falhar (por exemplo, `target` reapareceu entre os dois renames por um gravador concorrente), o erro reportado é apenas o da primeira falha e a árvore antiga fica órfã em `.name.previous-<uuid>` com `target` ausente. Além disso, `fs::remove_dir_all(&backup)` (`:497`) pressupõe diretório: teste `found04_07_previous_non_directory_tree_cleanup` mostrou que symlink para diretório é removido, mas **arquivo regular** deixa órfão:

   ```text
   swap_tree left orphan `.data.previous-*` entries:
   regular-file: replaced=["data"] orphans=[".data.previous-e4d512c4-d8f7-4d7a-8a89-dceb203145a4"]
   ```

3. **Staging dentro do `homebrew` e sem recuperação:** `StagingGuard` (`backup.rs:571-577`) só limpa via `Drop`; queda abrupta deixa `.restore-staging-*` com dados extraídos dentro do diretório de produção, e uma nova execução não os remove (F04-05). O staging deveria ficar fora da árvore servida ou ser reclamado no início da restauração.

4. **Cópia de arquivo sem checagem de tamanho:** `extract_tree_entry` (`backup.rs:419-424`) usa `std::io::copy(&mut entry.by_ref().take(size), &mut out)` e descarta o retorno; se o fluxo terminar antes de `size` bytes sem erro do leitor, o arquivo restaurado fica truncado silenciosamente. Vale validar `copied == size`.

5. **`chown_tree` repete o fail-open:** `backup.rs:512` usa `entries.filter_map(Result::ok)`, ignorando erros de entrada durante o chown executado como root (`main.rs:5146`, `restore_owner`).

6. **Concorrência com o daemon:** `run_restore_command` (`main.rs:5131-5149`) usa `acquire_maintenance_exclusive(&store)` e `service.is_active()`, mas a checagem e a troca não são atômicas entre si; a proteção depende do serviço estar parado. A janela entre a checagem do systemctl e as trocas permanece, e o `rename` de `data` pode falhar com `ENOTEMPTY` se `data` for recriado por outro gravador (o código não trata `EEXIST`/`ENOTEMPTY` no segundo rename).

## 5. Notas sobre a correção proposta

A correção descrita no achado é necessária e alinhada com as evidências, com dois reforços observados na validação:

- **Versionar o manifesto + distinguir ausente/vazia/com conteúdo + gravar entrada para cada raiz existente** resolve F04-01/F04-02, desde que a restauração **use o manifesto como fonte de verdade** (F04-06 prova que o campo `roots` hoje é ignorado).
- **Propagar erro de enumeração** resolve F04-03 (`backup.rs:229`) e, por simetria, deve cobrir `chown_tree:512`.
- **Manter as duas cópias anteriores até confirmação conjunta em disco** resolve F04-04/F04-05, mas exige também `fsync` de diretório (F04-08), limpeza/recuperação de staging e rollback cujo erro não seja descartado (F04-07).
- **Para backups antigos ambíguos (schema 1), preservar dados e avisar** é a único comportamento seguro compatível com a impossibilidade de distinguir `data/` vazio de `data/` ausente no formato atual.

## 6. Estado do repositório

Alterações apenas em testes e notas; código de produção intacto:

```text
?? crates/zerodeck-updater/tests/backup_found04.rs
?? crates/zerodeck-updater/tests/fixtures/found04_fault.c
?? notes/validation-found04.md
```
