# Импорт словаря и включение vocabulary

Документ описывает, как оператор загружает закреплённый снимок английского Wiktionary (Wiktextract), активирует его и включает флаг `LEWO_VOCABULARY_ENABLED`. Приложение само снимок не скачивает, миграции его не загружают. [Требования](../../specs/018-vocabulary-core/spec.md#migration-requirements-mandatory) · [ADR об импорте](../../specs/018-vocabulary-core/adrs/0001-dictionary-snapshot-import.md)

## Одобрение владельца

**Каждый шаг на проде (`lewo.app`) требует отдельного явного одобрения владельца.** Подготовка окружения, импорт, активация и включение флага одобряются по отдельности. Одобрение выпуска образа их не разрешает, и успешный шаг не разрешает следующий. Запишите, кто и когда одобрил шаг, вместе с меткой версии и digest.

Сначала пройдите всю процедуру на изолированном стенде с тем же файлом. На прод идёт только файл, digest которого проверен на стенде.

## 1. Подготовить окружение

- Выпущен образ с `/app/knowledge_import`, миграции применены. Флаг выключен.
- В Compose окружения есть сервис `knowledge-import` и переменные из [deploy/compose.yaml](../compose.yaml). Compose прода хранится в `config-cherryserver`, Compose стенда — в `deploy/isolated-test/compose.yaml`. На стенде сервис уже есть, а переменные лежат в `/srv/apps/lewo-isolated-test/secrets/vocabulary.env` (строки `ИМЯ=значение`, режим 0600). Их читает `compose-step.sh`. На прод сервис и переменные добавляются отдельным изменением.
- На диске есть место для файла (около 2,9 ГБ) и для строк в PostgreSQL (оценка — до 3 ГиБ на версию). При обновлении старая и новая версии хранятся одновременно. Распаковывать файл не нужно.

Миграции создают роли без права входа, а `grant-local-logins.sh` не создаёт для них LOGIN. Один раз создайте три LOGIN от имени `lewo_migrate` в интерактивном `psql`. `\password` запрашивает пароль и отправляет на сервер только его хеш:

```sql
CREATE ROLE lewo_knowledge_import_login LOGIN IN ROLE lewo_knowledge_import;
CREATE ROLE lewo_knowledge_login LOGIN IN ROLE lewo_knowledge;
CREATE ROLE lewo_learning_login LOGIN IN ROLE lewo_learning;
GRANT CONNECT ON DATABASE lewo
  TO lewo_knowledge_import_login, lewo_knowledge_login, lewo_learning_login;
\password lewo_knowledge_import_login
\password lewo_knowledge_login
\password lewo_learning_login
```

Для прода добавьте новые роли и в `restore-drill.sh` в `config-cherryserver`.

Пароль должен быть безопасен для URL, например из `openssl rand -hex 32`. Запишите адреса в закрытый файл окружения, который читает Compose, и не передавайте их в аргументах команд:

| Переменная | LOGIN | Кто получает |
| --- | --- | --- |
| `LEWO_DATABASE_KNOWLEDGE_IMPORT_URL` | `lewo_knowledge_import_login` | только `knowledge-import` |
| `LEWO_DATABASE_KNOWLEDGE_URL` | `lewo_knowledge_login` | `app` |
| `LEWO_DATABASE_LEARNING_URL` | `lewo_learning_login` | `app` |

Формат адреса: `postgres://<login>:<пароль>@postgres:5432/lewo`.

## 2. Скачать файл и закрепить digest

Нужен файл английского издания `raw-wiktextract-data.jsonl.gz`. Возьмите актуальную ссылку на [kaikki.org](https://kaikki.org/dictionary/rawdata.html). Файл по этой ссылке обновляется примерно раз в неделю, поэтому сохраните копию и дальше используйте только её.

Выполняйте команды этого и следующих шагов в одной сессии Bash:

```bash
set -euo pipefail
lewo_snapshot_url='<ссылка на raw-wiktextract-data.jsonl.gz>'
lewo_snapshot_dir=/srv/lewo-knowledge/2026-10-01   # новый пустой каталог, дата дампа
mkdir -p "$lewo_snapshot_dir"
curl --fail --location --proto '=https' \
  --output "$lewo_snapshot_dir/raw-wiktextract-data.jsonl.gz" "$lewo_snapshot_url"
gzip --test "$lewo_snapshot_dir/raw-wiktextract-data.jsonl.gz"
(cd "$lewo_snapshot_dir" && sha256sum raw-wiktextract-data.jsonl.gz | tee SHA256SUMS)
# Файл читает контейнер с uid 65532.
chmod 0755 "$lewo_snapshot_dir"
chmod 0644 "$lewo_snapshot_dir/raw-wiktextract-data.jsonl.gz"
```

Запишите в журнал операции digest, ссылку, время скачивания и дату дампа. Этот digest считается закреплённым. На прод перенесите тот же файл со стенда и выполните `sha256sum -c SHA256SUMS`. Не скачивайте его заново и не пересчитывайте digest, чтобы импорт прошёл.

## 3. Импортировать

На проде сначала получите одобрение на импорт. Метка версии уникальна для источника, до 128 символов. Используйте дату дампа.

```bash
lewo_label=enwiktionary-2026-10-01
lewo_sha256='<закреплённый digest>'
lewo_import=(docker compose -f deploy/compose.yaml --profile admin run --rm --no-deps
  -v "$lewo_snapshot_dir:/snapshot:ro" knowledge-import)

"${lewo_import[@]}" import \
  --file /snapshot/raw-wiktextract-data.jsonl.gz \
  --sha256 "$lewo_sha256" \
  --version-label "$lewo_label" | tee "import-$lewo_label.log"
```

На сервере замените `docker compose -f deploy/compose.yaml` на команду с его Compose и файлом окружения. Для прода это `docker compose --env-file /srv/apps/lewo/secrets/runtime.env --file /srv/apps/lewo/compose.yml`. Запускайте в `tmux`, чтобы обрыв SSH не прервал импорт.

Импорт идёт одной транзакцией. При несовпадении digest, повреждённой строке или обрыве версия не появляется, активная версия не меняется. Устраните причину и повторите команду с той же меткой.

## 4. Проверить отчёт

Команда выводит строку аудита JSON, затем отчёт. Сохраните весь вывод. Формат отчёта:

```text
imported enwiktionary-2026-10-01 (<n> lines, <n> batches, sha256 <digest>)
  en: <n> entry senses, 0 translations
  ru: 0 entry senses, <n> translations
  dropped unmapped_code: <n>
```

Активируйте версию, только если выполнено всё:

- Команда завершилась с кодом 0, метка и digest совпадают с закреплёнными.
- У `en` ненулевое число `entry senses`.
- Ненулевое число `translations` есть у каждого из тегов `ar`, `fr`, `he`, `it`, `pt-BR`, `pt-PT`, `ru`, `sr-Cyrl`, `sr-Latn`, `zh`, `zh-Hans`, `zh-Hant`. Отдельной строки `sr` не бывает.
- Числа по языкам и строки `dropped` близки к импорту того же файла на стенде или к прошлой версии. Большое `unmapped_code` ожидаемо: так считаются переводы на языки вне каталога. Резкий рост `unmapped_variant`, `invalid_gloss` или `invalid_form` означает, что формат источника мог измениться.
- Импорт занял не более 60 минут, а данные — не более 3 ГиБ.
- Только на стенде, при первом импорте закреплённого файла: замерено покрытие SC-003 и записано в [`l0-measurement.md`](../../specs/018-vocabulary-core/evidence/l0-measurement.md). Для 1000 самых частых английских слов с набором en, ru, fr не меньше 90% поисков дают хотя бы одно значение сразу на трёх языках. Способ замера описан там же. Ниже 90% — остановитесь: флаг на проде включать нельзя без решения владельца.

Если что-то не выполнено, остановитесь и передайте отчёт владельцу. Неактивированная версия не видна пользователям.

## 5. Активировать

На проде получите отдельное одобрение на активацию, приложив отчёт.

```bash
"${lewo_import[@]}" activate --version-label "$lewo_label" | tee "activate-$lewo_label.log"
```

Ожидаемый вывод — строка аудита и `activated enwiktionary-2026-10-01`. Если раньше была активна другая версия, добавится строка `superseded …` со сроком удаления её строк L0: 5 дней. Удаляет их приложение, пока флаг включён.

Активация сверяет сохранённые записи с новой версией и переключает поиск одной транзакцией. До её завершения поиск читает старую версию, но сохранение новых результатов ждёт. Прерванную активацию запустите ещё раз той же командой.

Проверьте состояние от имени `lewo_migrate`:

```sql
SELECT version_label, status, encode(file_digest, 'hex') AS sha256,
       imported_at, activated_at, delete_after
  FROM knowledge.source_versions ORDER BY imported_at;
```

Новая версия должна быть `active`, и активная версия должна быть одна. Этот же запрос нужен, если импорт или активация сообщили `audit record failed`: данные уже зафиксированы, повторять команду не нужно. Запишите в журнал метку, digest и времена из таблицы.

## 6. Включить флаг

На проде получите отдельное одобрение на включение. Включайте флаг только после активации: без активной версии поиск отвечает `source_unavailable`.

1. Задайте для `app` `LEWO_VOCABULARY_ENABLED=true`, `LEWO_DATABASE_KNOWLEDGE_URL` и `LEWO_DATABASE_LEARNING_URL`. Без любого из двух адресов или с общей ролью приложение не запустится.
2. Перезапустите приложение. Локально: `docker compose -f deploy/compose.yaml up -d app`. На проде измените настройки в `config-cherryserver` и примените `lewo-release.yml` с `-e lewo_release_approved=true`.
3. Проверьте, что `/ready` отвечает `200`. Затем отправьте запрос без токена к API. Адрес ниже — локальный:

   ```bash
   curl --silent --output /dev/null --write-out '%{http_code}\n' \
     -H 'content-type: application/json' -d '{"language":"en","form":"dog"}' \
     http://127.0.0.1:8080/api/v1/vocabulary/lookups
   ```

   С включённым флагом ответ `401`, с выключенным — `404`.
4. Войдите тестовым пользователем, найдите `dog` и проверьте значения, переводы и ссылку на Wiktionary.

## Откат

На проде каждое из этих действий тоже требует одобрения владельца.

- **Скрыть функцию:** верните `LEWO_VOCABULARY_ENABLED=false` и перезапустите приложение. Данные остаются на месте.
- **Вернуть прошлый образ:** новые схемы останутся неиспользованными и не мешают ему.
- **Вернуть прошлый словарь:** повторно активировать заменённую версию нельзя. Импортируйте её сохранённый файл с новой меткой, например `enwiktionary-2026-09-01-r2`, и пройдите шаги 3–5. Поэтому храните файл предыдущей версии и его `SHA256SUMS`.
