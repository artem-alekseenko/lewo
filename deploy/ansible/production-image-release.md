# Выпуск прод-образа LEWO

Образ для `lewo.app` готовится до слияния PR. CI проверяет уже собранного кандидата, а приёмник `config-cherryserver` закрепляет проверенный digest в инвентаре после успешной выкладки. Для выпуска текущего SHA `main` используйте [процедуру восстановления](#выпуск-текущего-main). [Спецификация 013](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/013-prebuilt-production-release/spec.md)

## Когда запускаются проверки

| Событие | Проверки и доставка |
| --- | --- |
| Открытие, повторное открытие или обновление head PR из `artem-alekseenko/lewo` в `main` | **Production candidate readiness** проверяет актуальность PR и при необходимости запускает **Prepare production candidate** на доверенном `main`. |
| Обычный PR | **CI** проверяет сообщения коммитов, зависимости и образ с конфигурацией `lewo-local-smoke`. Сборка образа читает кеш `main`, но не записывает его. PR только с `docs/` и Markdown CI не запускают. |
| Push в `main`, включая слияние PR | **CI** проверяет коммиты и проверяет уже подготовленного кандидата, если требуется доставка. |
| Push тега | **CI** проверяет зависимости и образ с конфигурацией `lewo-local-smoke`. Push в другие ветки CI не запускает: их проверяет PR. |
| Push в `test` | **Deploy test.lewo.app** собирает тестовый образ с Firebase-проектом `lewo-test`. |
| Ручной **CI** на выбранной ветке | Оставьте `revision`, `source_run` и `source_attempt` пустыми для полных проверок Rust, web и quickstart. Без `load_tests` пропускаются длинные нагрузочные и временные тесты. Включайте его перед выпуском, только если полный набор тестов Rust не прошёл локально на том же коде продукта. Для восстановления выпуска заполните все три поля на `main`. |

[CI](../../.github/workflows/ci.yml) · [Проверка образа](../../.github/workflows/check-image.yml) · [Выкладка тестовой ветки](../isolated-test/release-runbook.md)

## Анонс выпуска

Перед слиянием PR, который меняет то, что видят пользователи, добавьте запись в начало [анонсов](../../docs/announcements.md). Пишите простым языком и только о том, что уже будет работать на `lewo.app` после выпуска.

## Статус production-кандидата для PR

Откройте PR из ветки самого репозитория и обновите его относительно `main`. Успешный `production-candidate/readiness` на текущем head указывает дерево сборки и завершённую попытку **Prepare production candidate**. Для fork сначала перенесите проверенное изменение в ветку `artem-alekseenko/lewo`. [Production candidate readiness](../../.github/workflows/production-candidate-readiness.yml)

GitHub по умолчанию блокирует `pull_request_target` в публичных репозиториях, и **Production candidate readiness** падает со `startup_failure`. Событие разрешает политика **Allow pull_request_target for candidate readiness** в **Settings → Actions → Policies**. Она действует только на `production-candidate-readiness.yml` и разрешает `pull_request_target`, `workflow_dispatch` и `workflow_run`. Новое событие в этом workflow добавьте и в политику. [Политика GitHub по умолчанию](https://docs.github.com/en/actions/reference/security/securely-using-pull_request_target#default-policy-for-pull_request_target)

Если статус остаётся `pending` после завершения автоматической сборки или кандидат просрочен, запустите **Prepare production candidate** напрямую. При ошибке сборки или сканирования устраните её перед новым запуском. [Кандидат первого выпуска v2](https://github.com/artem-alekseenko/lewo/actions/runs/47537643078)

```bash
read -rp 'Номер открытого PR: ' pr_number
expected_head="$(gh pr view "$pr_number" --repo artem-alekseenko/lewo --json headRefOid --jq .headRefOid)" &&
  gh workflow run production-candidate.yml --repo artem-alekseenko/lewo --ref main \
    -f pr_number="$pr_number" -f expected_head="$expected_head"
```

После сборки проверьте, что последний статус `production-candidate/readiness` на этом SHA имеет состояние `success`, выставлен `github-actions[bot]` и ссылается на нужную попытку. Перед слиянием сверьте, что head PR и базовый `main` совпадают с `head_sha` и `base_sha` в `manifest.json`, а `expires_at` ещё не наступил. GitHub сохраняет успешный статус и после истечения срока кандидата.

```bash
gh api "repos/artem-alekseenko/lewo/commits/$expected_head/statuses" \
  --jq 'map(select(.context == "production-candidate/readiness")) | first | {state, creator: .creator.login, target_url, description}'
```

На текущем тарифе приватного репозитория GitHub возвращает 403 при настройке ruleset или branch protection. До появления обязательной проверки сверяйте статус вручную. Когда защита станет доступна, сделайте `production-candidate/readiness` от **GitHub Actions** обязательным для `main` и включите **Require branches to be up to date before merging**. [Настройка обязательных проверок](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches#require-status-checks-before-merging)

Merge commit, squash и rebase поддерживаются для однозначно определённого слитого PR, если полное дерево итогового SHA совпадает с деревом собранного синтетического merge commit и по-прежнему совпадают публичные входы и политика выпуска. После push проверка заново подтверждает происхождение и срок кандидата, хеш SBOM и digest в GHCR. SHA сборки остаётся в метке `org.opencontainers.image.revision`, а SHA назначения передаётся приёмнику отдельно.

Статус «No production release needed» опирается на [отметку о подтверждённой выкладке](#отметка-о-подтверждённой-выкладке) `LEWO_CONFIRMED_PRODUCTION`. Без неё кандидат требуется и для изменений документации. Проверка PR и CI на `main` считают отпечаток входов одинаково, по `LEWO_PROD_BUILDX_VERSION` и `LEWO_PROD_BUILDKIT_VERSION`. Если одна из переменных не задана, проверка PR запрашивает кандидата. Пропуск возможен при совпадении входов, когда весь diff от подтверждённой ревизии лежит в [разрешённых путях](../scripts/release_needed.py). В список входят `README.md` и эта инструкция по выпуску. Следующий docs-коммит после неудачной выкладки тоже требует кандидата, если накопленный diff затрагивает приложение.

## Входы сборки и артефакты

Задайте `LEWO_PROD_FIREBASE_API_KEY` и `LEWO_PROD_FIREBASE_APP_ID` в **Settings → Secrets and variables → Actions → Variables** репозитория `artem-alekseenko/lewo`. Возьмите `apiKey` и `appId` из веб-конфигурации Firebase. Сборка передаёт их как `VITE_FIREBASE_API_KEY` и `VITE_FIREBASE_APP_ID` вместе с `VITE_FIREBASE_PROJECT_ID=lewo-prod`, `VITE_FIREBASE_AUTH_DOMAIN=lewo-prod.firebaseapp.com` и пустым `VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT`. Платформа — `linux/amd64`, цель — `production` из `deploy/Containerfile`. Выдайте Lewo роль `Write` в **Manage Actions access** приватного пакета `lewo`.

Задайте `LEWO_PROD_BUILDX_VERSION` равной полному выводу `docker buildx version`, а `LEWO_PROD_BUILDKIT_VERSION` — значению поля `BuildKit version` (в старых версиях Buildx — `BuildKit`) из `docker buildx inspect --bootstrap lewo-candidate`. Workflow создаёт `lewo-candidate` с драйвером `docker-container` из образа `moby/buildkit:$LEWO_PROD_BUILDKIT_VERSION` и вычисляет fingerprint по фактическим версиям. Поэтому BuildKit меняется только при обновлении переменной; плавающий тег `buildx-stable-1` больше не влияет на кандидата. Buildx берётся из образа runner и после его обновления требует сверки `LEWO_PROD_BUILDX_VERSION`. При проверке на `main` CI сверяет его с fingerprint из настроенных версий, публичных аргументов, платформы и цели. После смены builder или входов сверьте обе версии и подготовьте свежего кандидата. Для запуска приёмника используются переменная `LEWO_RELEASE_APP_CLIENT_ID` и секрет `LEWO_RELEASE_APP_PRIVATE_KEY` GitHub App с доступом Actions Write к `config-cherryserver`. Тот же App должен быть установлен и на `lewo` с Actions Write: **Production candidate readiness** запускает им сборку кандидата. Запуск встроенным `github.token` не вызывает `workflow_run`, и статус `production-candidate/readiness` остался бы в `pending`.

Промежуточный кеш кандидата хранится в отдельном приватном пакете `ghcr.io/artem-alekseenko/lewo-production-build-cache:main`. Для прогрева запустите **Prepare production candidate** на `main` без входов. После успешного сканирования и проверки опубликованного образа задание **Publish the exact-main production build cache** публикует кеш для собранной ревизии `main`. Проверьте успешный статус самого задания и digest в журнале `oras cp`. Из-за `continue-on-error` весь workflow может завершиться успешно при сбое этого задания.

Проверьте приватность пакета и доступ Lewo на запись в **Manage Actions access**. Сборки PR используют кеш в режиме чтения и собирают слои с нуля, если кеш пуст. Для проверки повторного использования посмотрите в следующем запуске GitHub Actions успешный импорт `lewo-production-build-cache:main` и отметки `CACHED` у шагов `cargo chef cook` и `cargo build`. Запускайте **CI** с параметрами выпуска только для согласованной выкладки.

- **Prepare production candidate** собирает зафиксированные исходники PR или точного `main`, проверяет зависимости, формирует SBOM, выполняет поиск секретов и скан уязвимостей. После публикации и проверки образа в GHCR загружает `production-candidate-<run_attempt>` с файлами `manifest.json` и `application-image.cdx.json`. Срок пригодности кандидата — 24 часа с отметки сканирования, срок хранения артефакта — 2 дня. [Prepare production candidate](../../.github/workflows/production-candidate.yml)

## Приёмник и проверка выкладки

**CI** проверяет вершину `main` перед запуском **Deploy lewo.app** на `config-cherryserver/main`. Если push-запуск не находит подходящего кандидата PR, он сам запускает **Prepare production candidate** для точного `main`, ждёт его и проверяет результат. Так бывает после прямого push, при истечении срока кандидата или при изменении отпечатка политики выпуска. Отпечаток считается по файлам политики без тестов `deploy/scripts/test_*.py`, `deploy/scripts/fixtures/` и `image_archive_test_fixtures.py`. Если и эта сборка не прошла, результатом будет `missing-candidate`, при устаревшей вершине — `superseded`. Приёмник получает четыре строковых входа. `protocol_version` равен `2`, `revision` содержит итоговый SHA `main`, а `source_run` и `source_attempt` указывают на попытку **Prepare production candidate**. [Контракт приёмника](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/013-prebuilt-production-release/server-handoff.md)

GitHub App приёмника читает Actions, Contents, Pull requests и Actions Variables в Lewo. **CI** использует тот же App, чтобы [записать отметку о выкладке](#отметка-о-подтверждённой-выкладке), поэтому для Variables ему нужна запись. Для нового окружения проверьте контракт и короткий путь на изолированном стенде до переключения. [Runbook приёмника](https://github.com/artem-alekseenko/config-cherryserver/blob/main/docs/lewo-production-runbook.md)

Приёмник проверяет доказательства и выбирает `app-only` для совместимого обновления либо `full`, если нужен полный плейбук. Для подтверждения релиза проверяются digest запущенного образа и HTTP 200 на `/`, `/live` и `/ready`. **CI** читает `release-result.json` из артефакта `production-release-result-1` первой попытки приёмника. Сводка показывает результат, ожидание обоих workflow и время готовности по более поздней отметке из `/ready` и проверки digest. Для успешной автоматической выкладки `app-only` сводка фиксирует `over-budget`, если готовность подтверждена позже чем через 300 секунд от события push. Выкладка продолжается при превышении порога.

## Проверка результата приёмника

Отдельные ошибки опроса, включая `HTTP 404` сразу после запуска приёмника, **CI**
пропускает. Если статус не удалось прочитать 20 раз подряд (около 5 минут), **CI**
завершается с результатом `unknown`, хотя выкладка может продолжаться. Откройте
указанный в сводке запуск **Deploy lewo.app** и дождитесь
завершения его первой попытки. Возьмите `release-result.json` из артефакта
`production-release-result-1` и сверьте `revision`, `source_run`,
`source_attempt` и digest с кандидатом.

При `deployed` или `unchanged` подтвердите образ в production-инвентаре и
доступность `/`, `/live` и `/ready`, затем обновите
[отметку о выкладке](#отметка-о-подтверждённой-выкладке) вручную. Решение о повторном
запуске принимайте по результату исходной попытки приёмника.
[Runbook приёмника](https://github.com/artem-alekseenko/config-cherryserver/blob/main/docs/lewo-production-runbook.md)

## Отметка о подтверждённой выкладке

Переменная репозитория `LEWO_CONFIRMED_PRODUCTION` хранит последнюю подтверждённую выкладку.

```json
{"revision":"<SHA main>","public_input_sha256":"<отпечаток публичных входов кандидата>"}
```

После выкладки через **CI** отметка обновляется сама. Шаг **Record the confirmed release** в задании **Deploy lewo.app** записывает SHA `main` и отпечаток, с которым проверен кандидат. Запись выполняется при `deployed` и `unchanged`, если SHA и digest в результате приёмника совпали с ожидаемыми. При остальных результатах отметка не меняется. Более новую отметку шаг не перезаписывает, а пустую или испорченную заменяет.

Обновите или очистите отметку вручную в четырёх случаях.

- Выполнен откат на сервере. Укажите ревизию и отпечаток работающей выкладки.
- Выкладка прошла в обход **CI**, например через Ansible. Если отпечаток её входов неизвестен, очистите отметку.
- **CI** завершился с `unknown`. Сначала [проверьте результат приёмника](#проверка-результата-приёмника).
- В задании есть предупреждение `LEWO_CONFIRMED_PRODUCTION was not updated`. Готовое значение находится в сводке запуска. Перед записью убедитесь, что отметка не указывает на более новую выкладку.

Если состояние сервера нельзя подтвердить, в том числе после `failed`, очистите отметку. Следующий выпуск тогда потребует кандидата.

```bash
# Обновить
gh variable set LEWO_CONFIRMED_PRODUCTION --repo artem-alekseenko/lewo --body '<JSON из сводки>'
# Очистить
gh variable delete LEWO_CONFIRMED_PRODUCTION --repo artem-alekseenko/lewo
```

Для записи GitHub App выпуска нужно право **Variables: Read and write** на `lewo`. Шаг получает отдельный токен только с этим правом и только для `lewo`. Право распространяется на все переменные репозитория, включая версии сборщика и настройки Firebase. Без него выкладка завершается успешно, но с предупреждением.

## Восстановление выпуска

Если приёмник завершился ошибкой, сначала проверьте его `production-release-result-1/release-result.json` и состояние сервера. Когда тот же SHA остаётся вершиной `main`, а кандидат PR действителен, исправьте причину и повторите неуспешные задания исходного push-запуска **CI** в Lewo.

```bash
gh run rerun "$ci_run" --repo artem-alekseenko/lewo --failed
```

Здесь `ci_run` — ID исходного запуска Lewo. Повтор создаёт новый запуск приёмника. Каждая выкладка использует первую попытку нового запуска **Deploy lewo.app**.

### Выпуск текущего main

Push-запуск **CI** сам собирает кандидата для точного `main`, если кандидат PR не подошёл. Ручной путь нужен, только если push-запуск всё равно остановился с `missing-candidate`, например из-за сбоя этой сборки, и текущую ревизию нужно выпустить. Тогда устраните причину и подготовьте кандидата для точного SHA `main`.

#### Подготовить кандидата

1. В GitHub откройте **Actions → Prepare production candidate → Run workflow**.
2. Выберите ветку `main`, оставьте `pr_number` и `expected_head` пустыми и запустите workflow.
3. После успешной сборки скачайте артефакт `production-candidate-<номер попытки>` и откройте `manifest.json`.

Тот же запуск из терминала выглядит так.

```bash
gh workflow run production-candidate.yml --repo artem-alekseenko/lewo --ref main --json <<< '{}'
```

#### Выпустить подготовленный образ

Сверьте `build_sha` из манифеста с текущим SHA `main` и проверьте `expires_at`. Если `main` продвинулся или срок кандидата истёк, соберите кандидата заново.

После одобрения выпуска откройте **Actions → CI → Run workflow**, выберите `main` и заполните поля из `manifest.json`.

| Поле в CI | Поле в `manifest.json` |
| --- | --- |
| `revision` | `build_sha` |
| `source_run` | `run_id` |
| `source_attempt` | `run_attempt` |

Для запуска из терминала присвойте эти же значения одноимённым переменным.

```bash
gh workflow run ci.yml --repo artem-alekseenko/lewo --ref main \
  -f revision="$revision" -f source_run="$source_run" -f source_attempt="$source_attempt"
```

Дождитесь, пока **CI** подтвердит результат **Deploy lewo.app**.

## Ручной выпуск через Ansible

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

Все три скрипта должны завершиться с кодом 0. Поиск секретов разрешает только публичный Firebase-ключ в образе. Скан уязвимостей блокирует `CRITICAL` и `HIGH`. Находки `UNKNOWN` сохраняются в отчёте и не блокируют выпуск. Если блокирующая находка относится к пакету базового образа без исправления в Debian и приложение этот пакет не использует, добавьте точечное исключение (CVE, пакет и точная версия, с обоснованием) в [политику сканирования](../SECURITY_SCAN_POLICY.md), закоммитьте, отправьте и соберите заново уже из этого коммита. Исключение перестаёт действовать, когда версия пакета меняется. Запишите хеш SBOM из последней команды.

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
| `lewo_app_image` | `ghcr.io/artem-alekseenko/lewo@sha256:…` из манифеста кандидата или ручного шага 4 |
| `lewo_image_scan_status` | `passed` после проверки кандидата или успешных ручных шагов 2 и 4 для того же образа |
| `lewo_sbom_sha256` | Хеш `application-image.cdx.json` из манифеста кандидата или ручного шага 2 |

Комментарий над `lewo_app_image` укажите с коммитом LEWO, из которого собран образ. Сервер скачивает приватный пакет с учётными данными `vault_lewo_registry_username` и `vault_lewo_registry_password` из `host_vars/cherryserver_01/lewo-vault.yml`.

Дальше из корня `config-cherryserver`: `lewo-release.yml --check`, затем apply с `--limit cherryserver_01 -e lewo_release_approved=true`, по `docs/lewo-production-runbook.md`. Для существующего релиза playbook перед перезапуском делает зашифрованный бэкап базы.
