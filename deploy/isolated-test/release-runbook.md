# Выкладка изменений на test.lewo.app

Стенд на `cherryserver_01` обновляется при пуше в `test`. Для подготовки нового хоста используйте [инструкцию по автовыкладке](#разовая-настройка-автовыкладки). Для ручной выкладки используйте штатные плейбуки `config-cherryserver`.

## Обычная выкладка

После разовой настройки влейте рабочую ветку в `test` и отправьте её в GitHub.

```bash
read -rp 'Ветка для выкладки: ' lewo_test_source &&
  git switch test &&
  git pull --ff-only origin test &&
  git merge -- "$lewo_test_source" &&
  git push origin test
```

На `push` в `test` GitHub использует workflow из отправленного коммита. В этой ветке `ci.yml` исключает push в `test`, а `deploy-test.yml` запускает выкладку. Изменения этих файлов в `main` вступают в силу на стенде после переноса в `test`. Если ветку `test` удалили, пересоздайте её от актуальной `main`, чтобы получить оба правила запуска. [Как GitHub выбирает workflow](https://docs.github.com/en/actions/concepts/workflows-and-actions/workflows#workflow-triggers)

Workflow берёт `Containerfile` из отправленного коммита, включая версию Node.js для сборки. Он собирает образ с Firebase-проектом `lewo-test`, публикует его в `ghcr.io/artem-alekseenko/lewo-isolated-test-stand` и передаёт digest на хост. Выкладки выполняются по одной. Если во время сборки в `test` появился новый коммит, устаревший образ пропускается перед выкладкой. [Workflow в `test`](https://github.com/artem-alekseenko/lewo/blob/test/.github/workflows/deploy-test.yml) · [Containerfile в `test`](https://github.com/artem-alekseenko/lewo/blob/test/deploy/Containerfile)

Telegram сообщает об успехе после проверки digest запущенного контейнера, `/live`, `/ready` и HTTP 200 на [test.lewo.app](https://test.lewo.app/). При сбое сообщение указывает этап и содержит ссылку на запуск в GitHub Actions. После исправления причины повторите запуск в Actions или отправьте исправление в `test`.

## Проверка кеша сборки в Actions

При разрешённой выкладке в `test` откройте шаг **Build and publish by commit SHA**
в Actions. На первом запуске без кеша шаг соберёт образ с нуля. Проверьте успешный
экспорт `lewo-test-build-cache:test`: ошибка экспорта кеша не отменяет публикацию
образа. В следующем запуске проверьте успешный импорт манифеста этого же кеша
и попадания `CACHED` в сборке:

1. После правки только Vue шаг `cargo build` стадии `rust` должен переиспользоваться,
   а сборка `web` — выполниться заново.
2. После правки только реализации Rust (без изменений манифестов, `Cargo.lock`
   и toolchain) шаг `cargo chef cook` стадии `rust-deps` должен переиспользоваться,
   а `cargo build` стадии `rust` — выполниться заново.

Запишите ссылки на холодный запуск и оба запуска с кешем, SHA и длительность
шага **Build and publish by commit SHA** на одинаковых типах runner. Для каждой
правки вычтите длительность тёплой сборки из холодной на тех же входах, если
есть такой замер. Если доступен только первый холодный запуск на другом SHA,
укажите разницу как оценку. Отдельно запишите время шагов Rust и импорта/экспорта
кеша из лога BuildKit. Не включайте в замер очередь, SSH и HTTPS. Локальная
сборка Compose не проверяет доступ Actions к GHCR и не подтверждает эти замеры.

## Разовая настройка автовыкладки

Стенд уже подготовлен [ролью Ansible в `config-cherryserver`](ansible/README.md). Для автоматической выкладки используется его существующая конфигурация Compose, изолированный том PostgreSQL, секреты и HTTPS-сайт.

### На хосте стенда

Соединение по SSH должно быть доступно с GitHub-hosted runner. На хосте нужны Docker с Compose, `jq`, `curl`, `flock` и `getfacl`. Создайте отдельную учётную запись `lewo-test-deploy` с shell `/bin/sh`, входом по выделенному ключу и без групп `docker` и `sudo`. Для этой учётной записи используйте домашний каталог `/var/lib/lewo-test-deploy`, доступный на чтение для sshd и управляемый root.

```bash
sudo useradd --home-dir /var/lib/lewo-test-deploy --no-create-home --shell /bin/sh lewo-test-deploy
sudo install -d -o root -g root -m 0755 /var/lib/lewo-test-deploy /var/lib/lewo-test-deploy/.ssh
```

Из корня копии Lewo установите команду и её зависимости. Копия исходников для установки должна находиться под контролем администратора. Каталоги и файлы конфигурации стенда в `/srv/apps/lewo-isolated-test` также должны быть защищены от записи учётной записью `lewo-test-deploy`.

```bash
sudo install -d -o root -g root -m 0755 /usr/local/libexec/lewo-test-deploy
sudo install -d -o root -g root -m 0700 /etc/lewo-test-deploy/docker /var/log/lewo-test-deploy
sudo install -o root -g root -m 0755 deploy/isolated-test/deploy-image.sh /usr/local/sbin/lewo-test-deploy
lewo_helpers=deploy/isolated-test/ansible/roles/lewo_isolated_test/files
sudo install -o root -g root -m 0755 \
  "$lewo_helpers/compose-step.sh" "$lewo_helpers/check-before-app.sh" "$lewo_helpers/direct-health.sh" \
  /usr/local/libexec/lewo-test-deploy/
```

Создайте отдельный ключ на рабочей машине командой `ssh-keygen -t ed25519 -C lewo-test-actions -f ~/.ssh/lewo-test-actions -N ''`. Добавьте содержимое `~/.ssh/lewo-test-actions.pub` с указанным префиксом в `/var/lib/lewo-test-deploy/.ssh/authorized_keys`. Файл должен принадлежать root с режимом `0644`.

```text
restrict,command="/usr/bin/sudo -n /usr/local/sbin/lewo-test-deploy" ssh-ed25519 <публичный-ключ> lewo-test-actions
```

Через `sudo visudo -f /etc/sudoers.d/lewo-test-deploy` разрешите этой учётной записи только установленную команду. `""` ограничивает вызов командой без аргументов. Digest и SHA передаются одной строкой через stdin.

```sudoers
Defaults:lewo-test-deploy env_reset
lewo-test-deploy ALL=(root) NOPASSWD:NOSETENV: /usr/local/sbin/lewo-test-deploy ""
```

Настройте чтение приватного GHCR-пакета на хосте. Используйте учётную запись с доступом на чтение к пакету стенда и её токен `read:packages`. Docker сохранит учётные данные в выделенном каталоге, доступном root.

```bash
read -rp 'Имя пользователя GHCR: ' lewo_test_registry_user
read -rsp 'Токен GHCR для чтения: ' lewo_test_registry_token
printf '\n'
printf '%s' "$lewo_test_registry_token" |
  sudo docker --config /etc/lewo-test-deploy/docker login ghcr.io \
    --username "$lewo_test_registry_user" --password-stdin
unset lewo_test_registry_token
```

### В GitHub

В **Settings → Secrets and variables → Actions → Variables → Repository variables** репозитория `artem-alekseenko/lewo` уже заданы `LEWO_TEST_FIREBASE_API_KEY` (`apiKey`) и `LEWO_TEST_FIREBASE_APP_ID` (`appId`) из веб-конфигурации Firebase-проекта `lewo-test`. При смене конфигурации обновите значения там же. Workflow получает их при сборке образа для `test.lewo.app`.

Кеш BuildKit использует отдельный приватный GHCR-пакет `lewo-test-build-cache`
с тегом `test`. После первого экспорта проверьте, что пакет приватный и у
репозитория `artem-alekseenko/lewo` есть Write в **Manage Actions access**.
Если пакет существует заранее, те же условия нужны до первого запуска.
Достаточно `GITHUB_TOKEN` текущего задания сборки; доступ к кешу на хосте
стенда не нужен. Production-кандидат этот кеш не использует.

В настройках GHCR-пакета `lewo-isolated-test-stand` выдайте репозиторию `artem-alekseenko/lewo` право Write в **Manage Actions access**. Workflow публикует образ с `GITHUB_TOKEN`. В **Settings → Secrets and variables → Actions** добавьте параметры SSH и Telegram на уровне репозитория.

| Тип | Имя | Значение |
| --- | --- | --- |
| Repository variable | `LEWO_TEST_SSH_HOST` | DNS-имя или IP хоста для SSH |
| Repository variable | `LEWO_TEST_SSH_PORT` | Порт SSH. По умолчанию `22` |
| Repository variable | `LEWO_TEST_SSH_KNOWN_HOSTS` | Строка `known_hosts` с проверенным ключом сервера для указанного имени или IP. Для нестандартного порта используйте `[хост]:порт` |
| Repository secret | `LEWO_TEST_SSH_KEY` | Закрытый ключ выделенной SSH-учётной записи без парольной фразы, целиком с заголовком и окончанием |
| Repository variable | `LEWO_TEST_TELEGRAM_CHAT_ID` | ID чата. Для личного чата сначала отправьте боту `/start` |
| Repository secret | `LEWO_TEST_TELEGRAM_BOT_TOKEN` | Токен бота от BotFather |

Ограничьте запись в `test` доверенными участниками. Пуш в эту ветку даёт возможность выложить код на стенд. Создайте `test` от актуальной `main` и отправьте ветку в GitHub после настройки хоста и переменных. Первый пуш запустит выкладку. Проверьте сводку Actions и получение сообщения в Telegram.

## Разбор сбоя и ручная выкладка

Подробный вывод Compose сохраняется на хосте в `/var/log/lewo-test-deploy/`. Предыдущий digest записывается в лог конкретного запуска и показывается в шаге SSH. Для отката сверяйте совместимость старого образа с текущей схемой базы по [инструкции Ansible](ansible/README.md#rollback). Автоматическая выкладка не откатывает миграции.

Ниже описана ручная процедура для подготовленного стенда. Запускайте её, когда автоматическая выкладка не выполняется.

### 1. Собрать образ из нужной ревизии

По умолчанию соберите образ из текущего `origin/test`. Для другой ревизии задайте в `lewo_test_ref` ветку или SHA, доступные в локальном Git.

```bash
git fetch origin test
lewo_test_ref=origin/test
```

Для ручной сборки возьмите те же `apiKey` и `appId` из веб-конфигурации проекта `lewo-test`. Выполните строки ниже по одной и введите соответствующее значение после каждого приглашения Bash.

```bash
read -rsp 'API key проекта lewo-test: ' VITE_FIREBASE_API_KEY; printf '\n'
read -rp 'App ID проекта lewo-test: ' VITE_FIREBASE_APP_ID
```

Затем вставьте блок ниже в той же оболочке, открытой в checkout Lewo. Он выводит ревизию перед запуском Docker и имя образа с ID после успешной сборки.

```bash
lewo_build_test_image() {
  lewo_test_local_id=
  if [[ -z ${VITE_FIREBASE_API_KEY:-} || -z ${VITE_FIREBASE_APP_ID:-} ]]; then
    printf '%s\n' 'Задайте VITE_FIREBASE_API_KEY и VITE_FIREBASE_APP_ID для lewo-test.' >&2
    return 1
  fi

  lewo_repo="$(git rev-parse --show-toplevel)" || return
  lewo_test_rev="$(git rev-parse --verify "${lewo_test_ref}^{commit}")" || return
  lewo_test_image=ghcr.io/artem-alekseenko/lewo-isolated-test-stand
  lewo_test_tag="$lewo_test_image:$lewo_test_rev"
  lewo_test_wt="$(mktemp -d "${TMPDIR:-/tmp}/lewo-test-release.XXXXXX")" || return
  git worktree add --detach "$lewo_test_wt" "$lewo_test_rev" || return

  local worktree_status
  worktree_status="$(git -C "$lewo_test_wt" status --porcelain)" || return
  if [[ -n $worktree_status ]]; then
    printf 'Рабочее дерево сборки содержит изменения: %s\n' "$lewo_test_wt" >&2
    return 1
  fi

  printf 'Сборка %s из %s\n' "$lewo_test_tag" "$lewo_test_wt"
  VITE_FIREBASE_API_KEY="$VITE_FIREBASE_API_KEY" \
  VITE_FIREBASE_APP_ID="$VITE_FIREBASE_APP_ID" \
  VITE_FIREBASE_PROJECT_ID=lewo-test \
  VITE_FIREBASE_AUTH_DOMAIN=lewo-test.firebaseapp.com \
  VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test \
  docker buildx build --load --platform linux/amd64 --target production --progress plain \
    -f "$lewo_test_wt/deploy/Containerfile" -t "$lewo_test_tag" \
    --label "org.opencontainers.image.revision=$lewo_test_rev" \
    --build-arg VITE_FIREBASE_API_KEY \
    --build-arg VITE_FIREBASE_APP_ID \
    --build-arg VITE_FIREBASE_PROJECT_ID \
    --build-arg VITE_FIREBASE_AUTH_DOMAIN \
    --build-arg VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT "$lewo_test_wt" || return

  lewo_test_local_id="$(docker image inspect --format '{{.Id}}' "$lewo_test_tag")" || return
  printf 'Образ собран: %s\nImage ID: %s\n' "$lewo_test_tag" "$lewo_test_local_id"
}

if ! lewo_build_test_image; then
  printf '%s\n' 'Сборка остановлена. Смотрите сообщение выше.' >&2
fi
```

Vite вшивает эти значения в JavaScript при сборке. Пароли и HMAC-ключи подаются приложению на стенде при запуске. Требования к изоляции образа и данных описаны в [дизайне стенда](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/006-isolated-test-stand/deployment-design.md#fixed-isolated-resources).

### 2. Опубликовать образ и получить digest

Продолжите в той же оболочке после сообщения `Образ собран`. Для публикации нужен доступ на запись к приватному пакету GHCR.

Если сборка шла в другой оболочке, заполните переменные из её вывода. В `lewo_test_tag` укажите полную ссылку из строки `Образ собран`, а в `lewo_test_local_id` — значение из строки `Image ID`.

```bash
lewo_test_tag='<полная ссылка на собранный образ с тегом>'
lewo_test_local_id='<Image ID из вывода сборки>'
lewo_test_image="${lewo_test_tag%:*}"
lewo_test_rev="${lewo_test_tag##*:}"
```

```bash
(
  set -euo pipefail
  : "${lewo_test_local_id:?Сначала успешно соберите образ}"
  test "$(docker image inspect --format '{{.Id}}' "$lewo_test_tag")" = "$lewo_test_local_id"
  gh auth token | docker login ghcr.io -u artem-alekseenko --password-stdin
  docker push "$lewo_test_tag"
  lewo_test_digest="$(docker buildx imagetools inspect --format '{{json .Manifest}}' "$lewo_test_tag" |
    jq -er '.digest | select(test("^sha256:[0-9a-f]{64}$"))')"
  lewo_test_pin="$lewo_test_image@$lewo_test_digest"
  docker pull --platform linux/amd64 "$lewo_test_pin"
  test "$(docker image inspect --format '{{.Id}}' "$lewo_test_pin")" = "$lewo_test_local_id"
  test "$(docker image inspect --format '{{.Config.User}}' "$lewo_test_pin")" = '65532:65532'
  printf 'Revision %s\nImage %s\nexport LEWO_ISOLATED_IMAGE_DIGEST=%s\n' \
    "$lewo_test_rev" "$lewo_test_pin" "${lewo_test_digest#sha256:}"
)
```

`LEWO_ISOLATED_IMAGE_DIGEST` содержит 64 шестнадцатеричных символа digest манифеста из GHCR. Запишите SHA исходников и полную ссылку на образ в запись выкладки. Временный worktree можно удалить после сборки командой `git -C "$lewo_repo" worktree remove "$lewo_test_wt"` из другого каталога.

### 3. Обновить приложение стенда

Перед выкладкой запишите предыдущую ссылку на образ. На хосте её показывает `sudo docker inspect --format '{{.Config.Image}}' lewo-isolated-test-stand-app-1`. Существующий внешний том `lewo-isolated-test-stand-postgres-data-pg19` сохраняется.

Из корня `config-cherryserver` выполните команды ниже. Сначала выполните в этой оболочке строку `export LEWO_ISOLATED_IMAGE_DIGEST=…` из вывода шага 2. Плейбуки используют inventory и Vault ID `deploy` из `ansible.cfg`. Пароль GHCR берётся из `vault_lewo_test_registry_password` в Ansible Vault группы `web`.

```bash
set -euo pipefail
: "${LEWO_ISOLATED_IMAGE_DIGEST:?Укажите digest из шага 2}"
export LEWO_ISOLATED_IMAGE_DIGEST
export LEWO_GHCR_USERNAME=artem-alekseenko

./.venv/bin/ansible-playbook ansible/playbooks/isolated-directories.yml --limit cherryserver_01
./.venv/bin/ansible-playbook ansible/playbooks/isolated-release.yml --limit cherryserver_01
```

Плейбук скачивает закреплённый образ, удаляет временную конфигурацию Docker для входа в GHCR и запускает сервисы стенда. Он проверяет `/live` и `/ready` на `127.0.0.1:18080` и валидирует конфигурацию nginx перед перезагрузкой. Если новая версия не проходит проверку, используйте [процедуру отката стенда](ansible/README.md#rollback) с записанным предыдущим digest.

### 4. Проверить Google-вход после выкладки

Убедитесь, что `docker inspect` на хосте показывает новую ссылку на образ из строки `Image` в шаге 2 и что главная страница [test.lewo.app](https://test.lewo.app/) открывается по HTTPS. Для проверки восстановления сессии используйте новое приватное окно и тестовую учётную запись.

1. Войдите через Google и нажмите `F5` в той же вкладке. После проверки доступа должно вернуться состояние аккаунта без повторного входа.
2. Откройте `test.lewo.app` вручную в новой вкладке через `Ctrl+T`. В новой вкладке должна появиться форма входа.
3. Вернитесь в первую вкладку, нажмите **Выйти** и обновите страницу. Форма входа должна остаться на экране.

Запишите в результат выкладки digest, исходную ревизию и результат этих трёх проверок.
