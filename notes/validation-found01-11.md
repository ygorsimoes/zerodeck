# Validação independente — achados 01 e 11

Data: 2026-12-22
Base: `13fa000` (`feat(tui): add ratatui terminal dashboard and port release scripts to Rust (#117)`)
Ambiente: todos os testes e comandos foram executados em Docker (`docker compose --profile dev run --rm --no-deps -T dev ...`), usuário `dev` (`uid=1000`).

Nenhuma correção de produção foi aplicada. Os testes novos afirmam o contrato corrigido e, portanto, falham no código atual.

## Resumo dos vereditos

| Sub-achado | Veredito |
| --- | --- |
| 01 — `zerodeck backup --check` escreve/substitui arquivos | **CONFIRMADO** |
| 11a — `upgrade --check --json` falha sem privilégio ao ler estado protegido | **CONFIRMADO** |
| 11b — `zerodeckctl update --check-only --read-only --offline --json` emite texto humano | **CONFIRMADO** (com `preview` ativo) |
| 11c — nota de release gerada instrui `sudo zerodeck update` | **CONFIRMADO** |

## Arquivos de teste criados

- `crates/zerodeck-updater/tests/validation_findings_01_11.rs`
  - `finding_01_backup_check_does_not_replace_an_existing_output`
  - `finding_01_backup_check_does_not_create_an_absent_output`
  - `finding_11a_upgrade_check_reads_protected_state_through_the_privileged_path`
  - `finding_11b_update_check_offline_json_with_preview_active_emits_json`
- `crates/zerodeck-release/tests/release_notes_validation.rs`
  - `finding_11c_stable_release_notes_document_the_public_update_and_upgrade_commands`

Comandos de execução:

```bash
docker compose --profile dev run --rm --no-deps -T dev cargo test -p zerodeck-updater --test validation_findings_01_11 --locked -- --nocapture
docker compose --profile dev run --rm --no-deps -T dev cargo test -p zerodeck-release --test release_notes_validation --locked -- --nocapture
docker compose --profile dev run --rm --no-deps -T dev cargo fmt --all -- --check
```

`cargo fmt --all -- --check` passou (exit 0).

---

## Achado 01 — `zerodeck backup --check` escreve e substitui arquivos

**Veredito: CONFIRMADO.**

### Evidência no código

- `crates/zerodeck-updater/src/bin/zerodeck.rs:221-233` — `supports_check` inclui `CommandKind::Backup { .. }` (linha 230), então `run()` aceita `--check` para `backup`.
- `crates/zerodeck-updater/src/bin/zerodeck.rs:285-287` — a validação global de `--check` só rejeita comandos fora de `supports_check`.
- `crates/zerodeck-updater/src/bin/zerodeck.rs:427-435` — o ramo `CommandKind::Backup` monta `backup --output ... --homebrew ...` e **não encaminha nem rejeita `--check`**. O controlador é chamado como backup normal.
- `crates/zerodeck-updater/src/main.rs:203-210` — `zerodeckctl backup` não possui opção `--check`; o despacho em `main.rs:802` chama `run_backup_command`.
- `crates/zerodeck-updater/src/main.rs:5120-5123` — `run_backup_command` chama `create_backup(homebrew, output)` sem qualquer modo de verificação.
- `crates/zerodeck-updater/src/backup.rs:60-71` — nome de temporário determinístico (`<output>.partial`) criado com `File::create` (sem `create_new`/exclusividade; trunca ou segue symlink existente).
- `crates/zerodeck-updater/src/backup.rs:130-134` — `fs::rename(&partial, output)` substitui silenciosamente um arquivo já existente, sem confirmação. O arquivo final também herda o modo padrão do `File::create` (observado `0644`), não o modo do arquivo substituído.

### Saída real do teste (falha antes da correção)

```text
running 4 tests

thread 'finding_01_backup_check_does_not_replace_an_existing_output' panicked at crates/zerodeck-updater/tests/validation_findings_01_11.rs:185:5:
backup --check wrote with an existing output:
sentinel bytes changed: before=51 bytes after=371 bytes (prefix=[31, 139, 8, 0, 0, 0, 0, 0])
sentinel metadata mode changed: 33184 -> 33188
sentinel metadata len changed: 51 -> 371
sentinel metadata ino changed: 10035221 -> 10035224
sentinel metadata mtime changed: 1600000000 -> 1797956945
status=Some(0)
stdout:
backup: path=/tmp/zerodeck-validation-backup-check-existing-.../out-existing/backup.tar.gz sha256=... bytes=371

thread 'finding_01_backup_check_does_not_create_an_absent_output' panicked at crates/zerodeck-updater/tests/validation_findings_01_11.rs:233:5:
backup --check wrote without a prior output:
backup --check created /tmp/zerodeck-validation-backup-check-absent-.../out-absent/backup.tar.gz (370 bytes, prefix=[31, 139, 8, 0, 0, 0, 0, 0])
output directory changed: before=[] after=["backup.tar.gz"]
status=Some(0)
stdout:
backup: path=/tmp/zerodeck-validation-backup-check-absent-.../out-absent/backup.tar.gz sha256=... bytes=370
```

Os bytes `[31, 139, 8, ...]` são o cabeçalho gzip (`1f 8b 08`), provando que o sentinela de 51 bytes virou um arquivo gzip. O comando terminou com status `0`, sem `.partial` residual porque o `rename` ocorreu com sucesso.

### Riscos que a revisão não viu

- O `supports_check` é apenas uma lista de permissão: `status`, `doctor`, `logs`, `completions` e `backup` aceitam `--check`, mas o wrapper não encaminha a flag. Hoje isso só é grave em `backup` (mutável), mas a lista dá falsa sensação de cobertura.
- O temporário `<output>.partial` é previsível e criado com `File::create`, não exclusivo (`create_new`/nome único): em diretório gravável por terceiros permite truncar/seguir symlink; além disso, falha no meio deixa o `.partial` para trás.
- O backup normal sobrescreve o destino sem confirmação e cria o arquivo com modo `0644` (o sentinela `0640` virou `0644` no teste), potencialmente expondo configurações/tokens de plugins a outros usuários locais.
- Retirar apenas `Backup` de `supports_check` resolve o `--check` do wrapper, mas não corrige o temporário determinístico nem a confirmação antes de substituir no backup normal.

---

## Achado 11 — contrato da CLI e notas de release

### 11a — `upgrade --check --json` sem privilégio

**Veredito: CONFIRMADO.**

#### Evidência no código

- `crates/zerodeck-updater/src/bin/zerodeck.rs:248-267` — `needs_privilege` retorna `!cli.check` para `Upgrade` (linha 256), enquanto `Update` é sempre privilegiado (linha 250).
- `crates/zerodeck-updater/src/bin/zerodeck.rs:358-393` — `Update` e `Upgrade --check` são traduzidos para o mesmo comando do controlador: `update --check-only --read-only [--json]`.
- `crates/zerodeck-updater/src/bin/zerodeck.rs:460-465` — como `needs_privilege` é falso, o wrapper executa o controlador diretamente, sem `sudo`.
- `crates/zerodeck-updater/src/state.rs:595-601` — `UpdateState` usa `MODE = 0o600`; em instalação real o arquivo é root-owned.
- `crates/zerodeck-updater/src/main.rs:917-931` — `run_update` lê o estado mesmo com `--read-only` (`GenerationStore::open_existing` + `state.read()`), portanto precisa de privilégio para o estado 0600 de root.
- `crates/zerodeck-updater/src/main.rs:5382-5383` — estado em `<root>/state/update.json`.

#### Saída real do teste

```text
thread 'finding_11a_upgrade_check_reads_protected_state_through_the_privileged_path' panicked at crates/zerodeck-updater/tests/validation_findings_01_11.rs:301:5:
upgrade --check --json did not request the privileged controller path:
sudo log:

status=Some(1)
stdout:

stderr:
zerodeckctl: cannot read state/update.json: Permission denied (os error 13)
```

O log de `sudo` ficou vazio: o wrapper chamou o controlador diretamente. O controle negativo injetado simulando o estado protegido devolveu `Permission denied` e exit 1.

#### Evidência adicional com o controlador real

Execução real do par `zerodeck` + `zerodeckctl` compilados no container `dev` (`uid=1000`), com `state/update.json` em modo `000`:

```text
$ docker compose --profile dev run --rm --no-deps -T dev bash -lc '... zerodeck --controller /workspace/target/debug/zerodeckctl --root "$tmp/root" --json --check upgrade ...'
zerodeckctl: filesystem error at `/tmp/zd-val-real-cA2nWx/root/state/update.json`: Permission denied (os error 13)
exit=1
```

#### Riscos que a revisão não viu

- **Teste existente fixa o bug:** `crates/zerodeck-updater/tests/public_cli.rs:222-233` (`upgrade_check_is_unprivileged_and_read_only`) afirma `assert!(fixture.sudo().is_empty())`. Ao corrigir 11a, esse teste precisará ser atualizado; hoje ele protege o comportamento errado contra a regra do `AGENTS.md` de que comandos autorizados que leem estado root-owned pedem privilégio.
- A documentação do binário em `zerodeck.rs:3-5` já declara que o wrapper pede `sudo` para comandos que leem estado root-owned, contradizendo `Upgrade => !cli.check`.

### 11b — `update --check-only --read-only --offline --json` emite texto humano

**Veredito: CONFIRMADO**, condicionado a existir `preview` ativo no estado.

#### Evidência no código

- `crates/zerodeck-updater/src/main.rs:960-977` — com `persisted.preview.is_some()` e `check_only`, o ramo imprime texto humano (`print_release("available (preview active)", ...)` ou `"zerodeckctl: a development preview is active; no channel candidate"`) sem consultar `json`, e retorna `Ok(None)` (exit 0).
- O ramo `if offline` em `main.rs:978-1015` até respeita `--json`, mas nunca é alcançado quando há preview ativo porque o bloco do preview retorna antes.

#### Saída real do teste

```text
thread 'finding_11b_update_check_offline_json_with_preview_active_emits_json' panicked at crates/zerodeck-updater/tests/validation_findings_01_11.rs:364:9:
update --check-only --read-only --offline --json emitted non-JSON stdout (expected value at line 1 column 1):
status=Some(0)
stdout:
zerodeckctl: a development preview is active; no channel candidate

stderr:
```

Status `0` e stdout em texto humano, exatamente como descrito.

#### Riscos que a revisão não viu

- O ramo de preview também ignora `--quiet --json`: `if !quiet` suprime até o JSON, então `--quiet --json` pode não emitir nada; o teste existente de `quiet_suppresses_human_output_but_keeps_json` cobre o wrapper, não esse ramo do controlador.
- Quando há autorização persistida durante preview, o ramo chama `print_release("available (preview active)", ...)`, que também é texto humano e precisa de tratamento JSON próprio.
- O ramo de seleção fixada (`main.rs:933-957`) respeita `json`, mas também está sob `if !quiet`, mesma inconsistência.

### 11c — Nota de release e gerador indicam `sudo zerodeck update`

**Veredito: CONFIRMADO.**

#### Evidência no código

- `crates/zerodeck-release/src/release.rs:1515-1519` — no canal `stable`, `compose_body` gera:

```text
## Update

```bash
sudo zerodeck update
```

Stable follows the signed `stable` channel; rollback stays offline.
```

  O comando público `zerodeck update` é apenas consultivo (`zerodeck.rs:358-372` o traduz para `update --check-only --read-only`) e o próprio wrapper já escala via `sudo` quando necessário.
- Documentação do repositório já usa o contrato correto (`README.md:75-76`, `docs/guides/steamdeck.md:281-284`, `deploy/update/ARCHIVE-README.md.in:55-57`), mas o gerador da nota de release não foi atualizado.

#### Saída real do teste (cut estável completo com `gh`/`git-cliff` falsos, até o payload de criação da release)

```text
thread 'finding_11c_stable_release_notes_document_the_public_update_and_upgrade_commands' panicked at crates/zerodeck-release/tests/release_notes_validation.rs:236:5:
stable release notes do not document `zerodeck update --check`:
# ZeroDeck v0.2.0

`Stable` · 2026-12-22 · [Changelog](https://github.com/o/r/blob/v0.2.0/CHANGELOG.md) · [Compare](https://github.com/o/r/compare/24e1699b12e8e86034e8afd8d0aad80b4027d1c2...v0.2.0)

### Features

- **release:** validate notes

## Update

```bash
sudo zerodeck update
```

Stable follows the signed `stable` channel; rollback stays offline.
```

O teste percorre `cut` (planejamento, clone, `bump_version`, composição do corpo e `POST /releases`) e lê o `body` capturado; portanto prova o gerador real, não apenas texto estático.

#### Riscos que a revisão não viu

- Notas de releases já publicadas com esse texto continuam enganosas; a correção do gerador só vale para releases futuras.
- O bloco `beta` em `release.rs:1517-1519` só orienta `zerodeck switch beta` e não menciona `update --check`/`upgrade`; se o requisito for padronizar todos os canais, o teste cobre apenas o bloco `stable`.

---

## Observações de método

- Os testes usam os binários reais compilados pelo Cargo (`CARGO_BIN_EXE_zerodeck`, `CARGO_BIN_EXE_zerodeckctl`) e os testes são executados como usuário sem privilégios (`dev`), como no ambiente de instalação.
- No achado 11a, o teste de regressão usa um `sudo` e um controlador falsos porque o container `dev` não tem escalação real; a evidência adicional com o controlador real e `state/update.json` modo `000` reproduz a mesma mensagem de acesso negado.
- Os testes de release usam um repositório git temporário com `gh` e `git-cliff` falsos para exercitar `cut` de ponta a ponta.
