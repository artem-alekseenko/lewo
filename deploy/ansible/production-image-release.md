# Выпуск прод-образа LEWO

Прод `lewo.app` запускает образ `ghcr.io/artem-alekseenko/lewo`, закреплённый по digest в `config-cherryserver`. Успешный CI на push в `main` передаёт проверенного кандидата workflow `Deploy lewo.app` в `config-cherryserver` и ждёт результата выкладки.

Проект перехода к подготовке образа до мержа описан в [спецификации 013](../../specs/013-prebuilt-production-release/spec.md). Действующую процедуру ниже применять до включения нового маршрута в обоих репозиториях.

## Статус production-кандидата для PR

[Production candidate readiness](../../.github/workflows/production-candidate-readiness.yml) запрашивает кандидата для PR из самого `artem-alekseenko/lewo` в `main` при открытии, повторном открытии и обновлении head. Статус `production-candidate/readiness` выставляется на текущий head. Успешный статус кандидата указывает дерево и завершённую попытку **Prepare production candidate**. Для fork сначала перенесите проверенное изменение в ветку самого репозитория.

При настройке ruleset или branch protection для `main` выберите точный контекст `production-candidate/readiness` от **GitHub Actions** после первого успешного статуса и включите **Require branches to be up to date before merging**. Статус GitHub закреплён за коммитом, поэтому после обновления `main` обновите ветку PR и дождитесь статуса для нового head. Срок кандидата проверяется при выставлении готовности. Уже выставленный статус GitHub сохраняется после истечения срока. [Настройка обязательных проверок](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches#require-status-checks-before-merging).

Для обновления кандидата запустите **Production candidate readiness** через **Run workflow** на `main`. Укажите `pr_number` и текущий `expected_head`. После запроса статус остаётся `pending` до успешной подготовки. При сбое сборки или скана проверьте запуск **Prepare production candidate** и запросите кандидата заново. Для отдельного восстановления точного `main` запустите **Prepare production candidate** без входов PR.

Для статуса «No production release needed» задайте переменную репозитория `LEWO_CONFIRMED_PRODUCTION` в виде `{"revision":"<SHA main, подтверждённый при выкладке>","public_input_sha256":"<хеш публичных входов той же выкладки>"}`. Обновляйте пару после каждой подтверждённой выкладки и очищайте, если текущую выкладку нельзя подтвердить. Обработчик сверяет её с текущими входами сборки и классифицирует весь diff до дерева PR. При отсутствии доказательств совпадения он запрашивает кандидата.

## Кандидат из GitHub Actions по протоколу v1

Для первой публикации задайте `LEWO_PROD_FIREBASE_API_KEY` и `LEWO_PROD_FIREBASE_APP_ID` в **Settings → Secrets and variables → Actions → Variables** репозитория `artem-alekseenko/lewo`. Возьмите `apiKey` и `appId` из веб-конфигурации Firebase-проекта `lewo-prod`. В настройках приватного пакета `lewo` выдайте репозиторию `artem-alekseenko/lewo` роль `Write` в **Manage Actions access**.

Каждый push в `main`, включая push при слиянии PR, запускает [CI](../../.github/workflows/ci.yml) для итогового SHA. Когда `LEWO_PRODUCTION_RELEASE_PROTOCOL` не задана или равна `v1`, CI запускает полный набор проверок, затем собирает образ `linux/amd64`, проверяет его и публикует тег `ghcr.io/artem-alekseenko/lewo:<SHA>`. Затем CI скачивает образ по digest и сверяет его с проверенным локальным образом.

При `v2` push в `main` запускает проверку сообщений коммитов и проверку готового кандидата. Для полного набора Rust, web и quickstart запустите **CI** через **Run workflow**, выберите нужную ветку и оставьте `revision`, `source_run` и `source_attempt` пустыми.

В сводке `CI` блок **Lewo production candidate** и артефакт `production-release-inputs` содержат SHA коммита, ссылку на запуск и три поля для `lewo.yml`. Задание **Deploy lewo.app** ссылается на запуск релиза в `config-cherryserver`. Там сверяются SHA вершины `main`, происхождение образа и хеш SBOM. Плейбук выполняет штатный бэкап и миграции. После проверки digest запущенного контейнера и HTTP 200 на `/`, `/live` и `/ready` workflow записывает digest в инвентарь.

Если CI не подготовил кандидата, проверьте логи обязательных проверок и сканов. Ручная процедура ниже остаётся резервным способом сборки, проверки и публикации.

Чтобы временно приостановить публикацию, отключите вызов `production-image` в `ci.yml` и разрешите `check-image` для push в `main`. Обычная проверка образа продолжит работать с конфигурацией `lewo-local-smoke`.

Для остановки только автовыкладки отключите `Deploy lewo.app` в `config-cherryserver`. Для ручной выкладки возьмите digest из сводки CI для нужного SHA. Тег SHA служит для поиска кандидата в GHCR.

## 1. Сборка из чистого worktree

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

## 2. SBOM, поиск секретов и скан уязвимостей

```bash
export LEWO_APP_IMAGE="$lewo_tag"
bash deploy/scripts/generate-sbom.sh
bash deploy/scripts/secret-scan.sh
bash deploy/scripts/image-vuln-scan.sh
sha256sum artifacts/security/sbom/application-image.cdx.json
```

Все три скрипта должны завершиться с кодом 0. Поиск секретов разрешает только публичный Firebase-ключ в образе. Скан уязвимостей блокирует `CRITICAL`, `HIGH` и `UNKNOWN`. Если находка относится к пакету базового образа без исправления в Debian и приложение этот пакет не использует, добавьте точечное исключение (CVE, пакет и точная версия, с обоснованием) в [политику сканирования](../SECURITY_SCAN_POLICY.md), закоммитьте, отправьте и соберите заново уже из этого коммита. Исключение перестаёт действовать, когда версия пакета меняется. Запишите хеш SBOM из последней команды.

## 3. Повторная сборка: сбросить `artifacts/security`

Скрипты сканирования перезаписывают файлы в `artifacts/security`, а этот каталог отслеживается git. После первого прогона дерево перестаёт быть чистым, и проверка из шага 1 останавливает повторную сборку. Перед пересборкой в том же worktree верните каталог к закоммиченному состоянию:

```bash
git checkout -- artifacts
git clean -fd artifacts
test -z "$(git status --porcelain)"
```

Если нужен другой коммит, переключите worktree командой `git checkout --detach <коммит>` после этого сброса и повторите шаги 1 и 2.

## 4. Публикация в GHCR и digest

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

## 5. Куда записать результат в `config-cherryserver`

В `ansible/inventory/production/group_vars/web/lewo.yml`:

| Поле | Значение |
| --- | --- |
| `lewo_app_image` | `ghcr.io/artem-alekseenko/lewo@sha256:…` из сводки CI или ручного шага 4 |
| `lewo_image_scan_status` | `passed` из сводки CI или после успешных ручных шагов 2 и 4 для того же образа |
| `lewo_sbom_sha256` | Хеш `application-image.cdx.json` из сводки CI или ручного шага 2 |

Комментарий над `lewo_app_image` укажите с коммитом LEWO, из которого собран образ. Сервер скачивает приватный пакет с учётными данными `vault_lewo_registry_username` и `vault_lewo_registry_password` из `host_vars/cherryserver_01/lewo-vault.yml`.

Дальше из корня `config-cherryserver`: `lewo-release.yml --check`, затем apply с `--limit cherryserver_01 -e lewo_release_approved=true`, по `docs/lewo-production-runbook.md`. Для существующего релиза playbook перед перезапуском делает зашифрованный бэкап базы.
