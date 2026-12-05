# Выпуск прод-образа LEWO

Прод `lewo.app` запускает образ `ghcr.io/artem-alekseenko/lewo`, закреплённый по digest в `config-cherryserver`. Текущий режим выкладки — **v1**. Оставьте переменную репозитория Lewo `LEWO_PRODUCTION_RELEASE_PROTOCOL` пустой или равной `v1` до согласованного переключения. Подготовка кандидатов по v2 может работать параллельно с выкладкой по v1. [Спецификация 013](../../specs/013-prebuilt-production-release/spec.md)

## Когда запускаются проверки

| Событие | Проверки и доставка |
| --- | --- |
| Открытие, повторное открытие или обновление head PR из `artem-alekseenko/lewo` в `main` | **Production candidate readiness** проверяет актуальность PR и при необходимости запускает **Prepare production candidate** на доверенном `main`. |
| Обычный PR | **CI** проверяет сообщения коммитов, зависимости и образ с конфигурацией `lewo-local-smoke`. При v1 автоматически запускаются также полные проверки Rust, web и quickstart. |
| Push в `main`, включая слияние PR | При v1 **CI** проверяет коммиты, зависимости, Rust, web и quickstart, затем собирает, сканирует и публикует образ по SHA. При v2 **CI** проверяет коммиты и проверяет уже подготовленного кандидата, если требуется доставка. |
| Push в другую ветку или тег, кроме ветки `test` | **CI** проверяет зависимости и образ с конфигурацией `lewo-local-smoke`. При v1 автоматически запускаются также полные проверки Rust, web и quickstart. |
| Push в `test` | **Deploy test.lewo.app** собирает тестовый образ с Firebase-проектом `lewo-test`. |
| Ручной **CI** на выбранной ветке | Оставьте `revision`, `source_run` и `source_attempt` пустыми для полных проверок Rust, web и quickstart. Для восстановления по v2 заполните все три поля на `main`. |

[CI](../../.github/workflows/ci.yml) · [Проверка образа](../../.github/workflows/check-image.yml) · [Выкладка тестовой ветки](../../.github/workflows/deploy-test.yml)

## Статус production-кандидата для PR

Статус `production-candidate/readiness` выставляется на текущий head. Успешный статус кандидата указывает дерево и завершённую попытку **Prepare production candidate**. Для fork сначала перенесите проверенное изменение в ветку самого репозитория. [Production candidate readiness](../../.github/workflows/production-candidate-readiness.yml)

При настройке ruleset или branch protection для `main` выберите точный контекст `production-candidate/readiness` от **GitHub Actions** после первого успешного статуса и включите **Require branches to be up to date before merging**. Статус GitHub закреплён за коммитом, поэтому после обновления `main` обновите ветку PR и дождитесь статуса для нового head. Срок кандидата проверяется при выставлении готовности. Уже выставленный статус GitHub сохраняется после истечения срока. [Настройка обязательных проверок](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches#require-status-checks-before-merging).

Для обновления кандидата после истечения срока или сбоя сборки либо скана подставьте номер открытого PR и его текущий head. Если нужна сборка, статус становится `pending` до успешной подготовки.

```bash
gh workflow run production-candidate-readiness.yml --repo artem-alekseenko/lewo --ref main \
  -f pr_number="$pr_number" -f expected_head="$expected_head"
```

Merge commit, squash и rebase поддерживаются для однозначно определённого слитого PR, если полное дерево итогового SHA совпадает с деревом собранного синтетического merge commit и по-прежнему совпадают публичные входы и политика выпуска. После push проверка заново подтверждает происхождение и срок кандидата, хеш SBOM и digest в GHCR. SHA сборки остаётся в метке `org.opencontainers.image.revision`, а SHA назначения передаётся приёмнику отдельно.

Для статуса «No production release needed» задайте `LEWO_CONFIRMED_PRODUCTION` в виде `{"revision":"<SHA main, подтверждённый при выкладке>","public_input_sha256":"<хеш публичных входов той же выкладки>"}`. Обновляйте пару после подтверждённой выкладки и очищайте, если текущую выкладку нельзя подтвердить. Пропуск возможен, когда входы совпадают и весь diff от подтверждённой ревизии содержит только разрешённые пути документации и локального оркестратора. Следующий docs-коммит после неудачной выкладки по-прежнему требует кандидата, если накопленный diff затрагивает приложение.

## Входы сборки и артефакты

Задайте `LEWO_PROD_FIREBASE_API_KEY` и `LEWO_PROD_FIREBASE_APP_ID` в **Settings → Secrets and variables → Actions → Variables** репозитория `artem-alekseenko/lewo`. Возьмите `apiKey` и `appId` из веб-конфигурации Firebase. Сборка передаёт их как `VITE_FIREBASE_API_KEY` и `VITE_FIREBASE_APP_ID` вместе с `VITE_FIREBASE_PROJECT_ID=lewo-prod`, `VITE_FIREBASE_AUTH_DOMAIN=lewo-prod.firebaseapp.com` и пустым `VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT`. Платформа — `linux/amd64`, цель — `production` из `deploy/Containerfile`. Выдайте Lewo роль `Write` в **Manage Actions access** приватного пакета `lewo`.

Для v2 задайте `LEWO_PROD_BUILDX_VERSION` равной полному выводу `docker buildx version`, а `LEWO_PROD_BUILDKIT_VERSION` — значению поля `BuildKit version` (в старых версиях Buildx — `BuildKit`) из `docker buildx inspect --bootstrap default` на builder кандидата. При проверке на `main` CI пересчитывает fingerprint из настроенных версий, публичных аргументов, платформы и цели. Кандидат использует фактические версии. После изменения входов подготовьте свежего кандидата. Для dispatch в обоих режимах используются переменная `LEWO_RELEASE_APP_CLIENT_ID` и секрет `LEWO_RELEASE_APP_PRIVATE_KEY` GitHub App с доступом Actions Write к `config-cherryserver`.

- **Prepare production candidate** собирает зафиксированные исходники PR или точного `main`, проверяет зависимости, формирует SBOM, выполняет поиск секретов и скан уязвимостей. После публикации и проверки образа в GHCR загружает `production-candidate-<run_attempt>` с файлами `manifest.json` и `application-image.cdx.json`. Срок пригодности кандидата — 24 часа с отметки сканирования, срок хранения артефакта — 2 дня. [Prepare production candidate](../../.github/workflows/production-candidate.yml)
- В v1 блок **Lewo production candidate** в сводке **CI** и артефакт `production-release-inputs` с файлом `lewo-production-image.yml` содержат SHA коммита, ссылку на запуск, закреплённый digest, результат проверки и хеш SBOM.

## Приёмник и переключение

1. Установите на `main` репозитория `artem-alekseenko/config-cherryserver` совместимый с v1 и v2 workflow **Deploy lewo.app** (`.github/workflows/lewo-production-release.yml`). В v1 он принимает `revision` и `source_run` от push-запуска **CI**. В v2 он принимает четыре строковых входа: `protocol_version=2`, итоговый SHA Lewo `main` в `revision` и `source_run` с `source_attempt` от **Prepare production candidate**. Проверьте обе стороны контракта и короткий путь на изолированном стенде. Базовая ревизия приёмника `410f252` предшествует реализации v2. [Контракт приёмника](../../specs/013-prebuilt-production-release/server-handoff.md)
2. После появления workflow подготовки на Lewo `main` проверьте артефакты и статус на реальном PR, пока выкладка идёт по v1. Настройте обязательный статус и актуальность ветки по инструкции выше.
3. После проверки приёмника и с одобрения владельца задайте `LEWO_PRODUCTION_RELEASE_PROTOCOL=v2` в Lewo. При push в `main` активен один маршрут доставки. **CI** заново проверяет вершину `main` перед dispatch. При отсутствии подходящего кандидата получает `missing-candidate`, а при устаревшей вершине — `superseded`.

Приёмник v2 проверяет доказательства и выбирает `app-only` для совместимого обновления либо `full`, если нужен полный плейбук. Для подтверждения релиза проверяются digest запущенного образа и HTTP 200 на `/`, `/live` и `/ready`. **CI** читает `release-result.json` из артефакта `production-release-result-1` первой попытки приёмника. Сводка показывает результат, ожидание обоих workflow и время готовности по более поздней отметке из `/ready` и проверки digest. Для успешной автоматической выкладки `app-only` сводка фиксирует `over-budget`, если готовность подтверждена позже чем через 300 секунд от события push. Выкладка продолжается при превышении порога.

## Восстановление и возврат на v1

После прямого push без подходящего кандидата, истечения срока, удаления артефакта или сбоя GHCR подготовьте кандидата из точного текущего Lewo `main`. Запустите **Prepare production candidate** на `main` без входов PR.

```bash
gh workflow run production-candidate.yml --repo artem-alekseenko/lewo --ref main --json <<< '{}'
```

Дождитесь успешного завершения этого запуска. Из его артефакта `production-candidate-<run_attempt>` возьмите из `manifest.json` значения `build_sha`, `run_id` и `run_attempt` и присвойте их переменным `revision`, `source_run` и `source_attempt`. Если `main` продвинулся, повторите подготовку. При включённом v2 запустите повторное продвижение через **CI**.

```bash
gh workflow run ci.yml --repo artem-alekseenko/lewo --ref main \
  -f revision="$revision" -f source_run="$source_run" -f source_attempt="$source_attempt"
```

Для возврата к v1 владелец задаёт прежний режим в Lewo.

```bash
gh variable set LEWO_PRODUCTION_RELEASE_PROTOCOL --repo artem-alekseenko/lewo --body v1
```

Следующий push в `main` снова запускает полный CI и сборку образа по v1. Для выпуска уже существующего SHA `main` используйте проверенный результат его v1 CI или ручную процедуру ниже по согласованию с владельцем.

## Ручной выпуск по v1

### 1. Сборка из чистого worktree

Собирайте утверждённый и уже отправленный в GitHub коммит в отдельном worktree. Неотслеживаемые файлы основного checkout не должны попасть в контекст сборки, а метка `org.opencontainers.image.revision` должна указывать на коммит, который есть в репозитории. Хост сервера — `x86_64`, платформа образа — `linux/amd64`.

В образ вшиваются только четыре публичных значения веб-конфигурации Firebase проекта `lewo-prod` из консоли Firebase. `storageBucket`, `messagingSenderId` и `measurementId` не передаются. `VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT` для прода не задаётся.

```bash
set -euo pipefail
git -C ~/projects/my/lewo fetch origin
lewo_wt=/tmp/lewo-release
git -C ~/projects/my/lewo worktree add --detach "$lewo_wt" origin/main
cd "$lewo_wt"
test -z "$(git status --porcelain)"
lewo_rev="$(git rev-parse HEAD)"
lewo_tag="ghcr.io/artem-alekseenko/lewo:$lewo_rev"

export VITE_FIREBASE_API_KEY='<apiKey из консоли lewo-prod>'
export VITE_FIREBASE_AUTH_DOMAIN=lewo-prod.firebaseapp.com
export VITE_FIREBASE_PROJECT_ID=lewo-prod
export VITE_FIREBASE_APP_ID='<appId из консоли lewo-prod>'

docker buildx build --load --platform linux/amd64 --target production \
  -f deploy/Containerfile -t "$lewo_tag" \
  --label "org.opencontainers.image.revision=$lewo_rev" \
  --build-arg VITE_FIREBASE_PROJECT_ID --build-arg VITE_FIREBASE_AUTH_DOMAIN \
  --build-arg VITE_FIREBASE_APP_ID --build-arg VITE_FIREBASE_API_KEY .
lewo_scanned_id="$(docker image inspect --format '{{.Id}}' "$lewo_tag")"
```

### 2. SBOM, поиск секретов и скан уязвимостей

```bash
export LEWO_APP_IMAGE="$lewo_tag"
bash deploy/scripts/generate-sbom.sh
bash deploy/scripts/secret-scan.sh
bash deploy/scripts/image-vuln-scan.sh
sha256sum artifacts/security/sbom/application-image.cdx.json
```

Все три скрипта должны завершиться с кодом 0. Поиск секретов разрешает только публичный Firebase-ключ в образе. Скан уязвимостей блокирует `CRITICAL`, `HIGH` и `UNKNOWN`. Если находка относится к пакету базового образа без исправления в Debian и приложение этот пакет не использует, добавьте точечное исключение (CVE, пакет и точная версия, с обоснованием) в [политику сканирования](../SECURITY_SCAN_POLICY.md), закоммитьте, отправьте и соберите заново уже из этого коммита. Исключение перестаёт действовать, когда версия пакета меняется. Запишите хеш SBOM из последней команды.

### 3. Повторная сборка со сбросом `artifacts/security`

Скрипты сканирования перезаписывают файлы в `artifacts/security`, а этот каталог отслеживается git. После первого прогона дерево перестаёт быть чистым, и проверка из шага 1 останавливает повторную сборку. Перед пересборкой в том же worktree верните каталог к закоммиченному состоянию:

```bash
git checkout -- artifacts
git clean -fd artifacts
test -z "$(git status --porcelain)"
```

Если нужен другой коммит, переключите worktree командой `git checkout --detach <коммит>` после этого сброса и повторите шаги 1 и 2.

### 4. Публикация в GHCR и digest

Публикуйте тот же локальный образ, который прошёл проверки. Токен GitHub CLI должен иметь право `write:packages`. Пакет приватный.

```bash
gh auth token | docker login ghcr.io -u artem-alekseenko --password-stdin
test "$(docker image inspect --format '{{.Id}}' "$lewo_tag")" = "$lewo_scanned_id"
docker push "$lewo_tag"
lewo_digest="$(docker buildx imagetools inspect --format '{{json .Manifest}}' "$lewo_tag" |
  jq -er '.digest | select(test("^sha256:[0-9a-f]{64}$"))')"
lewo_pin="ghcr.io/artem-alekseenko/lewo@$lewo_digest"
docker pull --platform linux/amd64 "$lewo_pin"
test "$(docker image inspect --format '{{.Id}}' "$lewo_pin")" = "$lewo_scanned_id"
printf 'lewo_app_image: %s\n' "$lewo_pin"
```

В инвентарь записывается digest манифеста из реестра, а не локальный ID образа. После публикации удалите worktree: `git -C ~/projects/my/lewo worktree remove --force "$lewo_wt"`.

### 5. Куда записать результат в `config-cherryserver`

В `ansible/inventory/production/group_vars/web/lewo.yml`:

| Поле | Значение |
| --- | --- |
| `lewo_app_image` | `ghcr.io/artem-alekseenko/lewo@sha256:…` из сводки CI или ручного шага 4 |
| `lewo_image_scan_status` | `passed` из сводки CI или после успешных ручных шагов 2 и 4 для того же образа |
| `lewo_sbom_sha256` | Хеш `application-image.cdx.json` из сводки CI или ручного шага 2 |

Комментарий над `lewo_app_image` укажите с коммитом LEWO, из которого собран образ. Сервер скачивает приватный пакет с учётными данными `vault_lewo_registry_username` и `vault_lewo_registry_password` из `host_vars/cherryserver_01/lewo-vault.yml`.

Дальше из корня `config-cherryserver`: `lewo-release.yml --check`, затем apply с `--limit cherryserver_01 -e lewo_release_approved=true`, по `docs/lewo-production-runbook.md`. Для существующего релиза playbook перед перезапуском делает зашифрованный бэкап базы.
