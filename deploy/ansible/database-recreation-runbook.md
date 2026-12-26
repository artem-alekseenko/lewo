# Пересоздание базы данных test.lewo.app и lewo.app

Фича 031 заменила 44 старых файла миграций одним начальным файлом на модуль. `migrate` нового образа останавливается на базе со старым журналом миграций и ничего в ней не меняет (FM-001). Прежний образ не работает на новой базе. Поэтому стирание базы и выкладка нового образа выполняются в одном окне обслуживания: сначала на `test.lewo.app`, затем на `lewo.app`. Данные не переносятся, словарь загружается заново из закреплённых файлов. [Требования FR-009, FM-002 и FM-003](../../specs/031-current-state-baseline/spec.md) · [Шаги владельца](../../specs/031-current-state-baseline/quickstart.md)

Каждый шаг запишите в журнал окна: время, команду, результат и имя файла с выводом. Шаблон журнала — в конце документа.

## Хост общий

**`test.lewo.app` и `lewo.app` работают на одном хосте `cherryserver_01`.** Там же работают Compose-проекты `lewo-isolated-test-stand` и `lewo-production` и другие контейнеры хоста. Стирайте только том окружения, с которым работаете, по полному имени из таблицы ниже. Не запускайте `docker volume prune`, `docker system prune`, `docker compose down -v` и `docker rm -f` по шаблону: они удаляют чужие данные. Перед каждой командой на проде сверьте, что переменные сессии указывают на прод, а не на стенд, и наоборот.

| | `test.lewo.app` | `lewo.app` |
|---|---|---|
| Compose | `/usr/local/libexec/lewo-test-deploy/compose-step.sh` | `docker compose --env-file /srv/apps/lewo/secrets/runtime.env --file /srv/apps/lewo/compose.yml` |
| Том PostgreSQL | `lewo-isolated-test-stand-postgres-data-pg19` | `lewo-production-postgres-data-pg19` |
| Порт приложения на хосте | `127.0.0.1:18080` | `127.0.0.1:18081` |
| Выкладка образа | [шаг 3 выкладки стенда](../isolated-test/release-runbook.md#3-обновить-приложение-стенда) | [выпуск прод-образа](production-image-release.md) и `lewo-release.yml` в `config-cherryserver` |
| Страница обслуживания | нет, приложение просто останавливается | на уровне входящего трафика по [runbook приёмника](https://github.com/artem-alekseenko/config-cherryserver/blob/main/docs/lewo-production-runbook.md) |

## 0. Одобрение и подготовка

**Каждое окружение пересоздаётся только по отдельному явному одобрению владельца.** Одобрение стенда не разрешает прод. На проде отдельно одобряются окно, стирание после передачи числа аккаунтов, выпуск образа, импорт, активация, `rank` и включение флага словаря, как в [runbook импорта](knowledge-import-runbook.md#одобрение-владельца). Запишите, кто и когда одобрил каждый шаг.

До окна проверьте:

- Новый образ собран из ревизии с фичей 031, полные наборы тестов Rust, web и quickstart прошли. Для стенда образ опубликован и его digest известен ([шаги 1 и 2 выкладки стенда](../isolated-test/release-runbook.md#1-собрать-образ-из-нужной-ревизии)). Для прода PR выпуска готов, `production-candidate/readiness` успешен, анонс написан, если пользователи увидят изменение.
- Закреплённые файлы словаря и частотных данных лежат на хосте с `SHA256SUMS`: каталог снимка `/srv/lewo-knowledge/2026-10-01` (SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`) и каталог частотных данных из [раздела 6.1](knowledge-import-runbook.md#61-скачать-и-проверить-файлы). Заново их не скачивайте.
- **Прод: pre-release backup.** `lewo-release.yml` для существующего релиза до перезапуска делает зашифрованный бэкап базы: задача `ansible/roles/lewo_app/tasks/backup.yml` запускает `lewo-backup.service`, а `ansible/roles/lewo_app/files/backup.sh` выполняет `compose exec -T postgres pg_dump … lewo`. Поэтому при выкладке сервис `postgres` должен работать, и база `lewo` в нём должна существовать ([обновление PostgreSQL](postgresql-19-server-upgrade.md#1-подготовить-релиз-и-окно)). Этот runbook выполняет условие сам: после стирания и при возврате он запускает только сервис `postgres` на пустом или восстановленном томе (разделы 7 и 12). Официальный образ создаёт в пустом томе роль `lewo_migrate` с паролем из `runtime.env` и пустую базу `lewo`. В ревизии `config-cherryserver` из PR выпуска до окна проверьте, что бэкап по-прежнему устроен так. Если PR выпуска меняет pre-release backup, остановитесь до стирания и согласуйте последовательность с владельцем.
- На диске хватает места на дамп, его зашифрованную копию и временный том пробного восстановления. Ориентир — размер тома: `docker system df -v`.
- Длительность окна. На проде импорт, активация и `rank` словаря заняли около 8 минут (фича 030). Время дампа и пробного восстановления замерьте на стенде и закладывайте его в окно прода. Пользователей на `lewo.app` нет (POL-001), но страница обслуживания видна всем.

## 1. Начать сессию

Выполняйте все команды от root на хосте в одной вложенной оболочке `bash`. Из-за `set -e` любая ошибка и любой непустой `diff` закрывают её: это остановка, а не повод пропустить шаг. Каталог `/root` здесь служит закрытым местом для временных файлов.

Каждая сессия начинается с общих переменных окружения:

```bash
set -euo pipefail
umask 077
lewo_env=test                                  # или prod
lewo_key="/root/lewo-031-$lewo_env-backup.key"
```

Для стенда:

```bash
lewo_compose=(/usr/local/libexec/lewo-test-deploy/compose-step.sh)
lewo_volume=lewo-isolated-test-stand-postgres-data-pg19
lewo_port=18080
```

Для прода:

```bash
lewo_compose=(docker compose --env-file /srv/apps/lewo/secrets/runtime.env --file /srv/apps/lewo/compose.yml)
lewo_volume=lewo-production-postgres-data-pg19
lewo_port=18081
```

**Первая сессия.** Окружение ещё работает. Определите прежний образ приложения. На стенде помощник Compose требует digest текущего образа, поэтому образ читается по имени контейнера:

```bash
lewo_old_image="$(docker inspect --format '{{.Config.Image}}' lewo-isolated-test-stand-app-1)"
export LEWO_ISOLATED_IMAGE_DIGEST="${lewo_old_image##*@sha256:}"
```

На проде:

```bash
lewo_old_image="$(docker inspect --format '{{.Config.Image}}' "$("${lewo_compose[@]}" ps -q app)")"
```

Затем на обоих окружениях сохраните ссылки на прежние образы:

```bash
lewo_work="$(mktemp -d "/root/lewo-031-$lewo_env.XXXXXX")"
test -n "$lewo_old_image"
lewo_pg_id="$("${lewo_compose[@]}" ps -q postgres)"
lewo_pg_image="$(docker inspect --format '{{.Config.Image}}' "$lewo_pg_id")"
docker inspect --format '{{range .Mounts}}{{if eq .Destination "/var/lib/postgresql"}}{{println .Name}}{{end}}{{end}}' "$lewo_pg_id"
docker volume inspect --format '{{json .Labels}}' "$lewo_volume" | tee "$lewo_work/volume-labels.json"
printf '%s\n%s\n' "$lewo_old_image" "$lewo_pg_image" | tee "$lewo_work/images.txt"
test "$(wc -l < "$lewo_work/images.txt")" -eq 2
```

На стенде также сохраните файл флага словаря:

```bash
cp -p /srv/apps/lewo-isolated-test/secrets/vocabulary.env "$lewo_work/vocabulary.env.before"
```

**Возобновление.** Если сессия закрылась, выполните общий блок и блок своего окружения, затем этот блок вместо блока первой сессии. Он не обращается к контейнерам: после `stop app` или `down` их уже нет. Продолжайте с прерванного шага.

```bash
lewo_work=/root/lewo-031-…                     # прежний путь из журнала
test -s "$lewo_work/images.txt"
lewo_old_image="$(sed -n 1p "$lewo_work/images.txt")"
lewo_pg_image="$(sed -n 2p "$lewo_work/images.txt")"
```

Обе ветки заканчиваются одинаково. На стенде `LEWO_ISOLATED_IMAGE_DIGEST` — digest образа, который сейчас выложен на стенде: прежнего до раздела 8 и нового после него.

```bash
lewo_psql=("${lewo_compose[@]}" exec -T postgres psql -X -At -v ON_ERROR_STOP=1 -U lewo_migrate -d lewo)
export LEWO_ISOLATED_IMAGE_DIGEST="${lewo_old_image##*@sha256:}"   # только стенд; после раздела 8 — digest нового образа
```

Имя тома из `docker inspect` должно совпасть с `$lewo_volume`. Если нет, остановитесь. Запишите в журнал прежний образ приложения и образ PostgreSQL: они нужны для пути назад. Метки тома покажут, кто его создал: без меток `com.docker.compose.*` том внешний, и пустой том после стирания создаёте вы (раздел 7). Тома стенда и прода внешние.

Помните ловушку из [обновления PostgreSQL](postgresql-19-server-upgrade.md#ловушки): `compose exec` читает стандартный ввод. Команды ниже передают SQL через `<` или heredoc; другим `exec` добавляйте `</dev/null`.

Запишите три запроса в файлы. Они только читают данные и не выводят идентификаторов людей, адресов и токенов:

```bash
cat > "$lewo_work/accounts.sql" <<'SQL'
SELECT 'policy_principals', count(*) FROM identity_access.policy_principals
UNION ALL SELECT 'product_users', count(*) FROM identity_access.product_users
UNION ALL SELECT 'deleted_identity_tombstones', count(*) FROM identity_access.deleted_identity_tombstones
UNION ALL SELECT 'language_profiles', count(*) FROM language_profile.language_profiles
UNION ALL SELECT 'saved_words', count(*) FROM learning.learning_units
UNION ALL SELECT 'consent_principals', count(DISTINCT principal_key) FROM account_policy.evidence_events
UNION ALL SELECT 'entitlement_principals', count(DISTINCT principal_key) FROM account_policy.entitlement_revisions;
SQL

cat > "$lewo_work/state.sql" <<'SQL'
SELECT 'ledger', count(*) FROM public._sqlx_migrations;
SELECT 'beta_end', to_char(to_timestamp(ends_at / 1000000.0) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
  FROM account_policy.beta_revisions ORDER BY revision DESC LIMIT 1;
SELECT 'documents', count(*) FROM account_policy.documents;
SELECT 'dictionary', coalesce(string_agg(version_label, ',' ORDER BY version_label), '-')
  FROM knowledge.source_versions WHERE status = 'active';
SELECT 'logins', string_agg(rolname, ',' ORDER BY rolname) FROM pg_roles WHERE rolcanlogin;
SELECT 'roles', md5(string_agg(rolname || ':' || rolcanlogin || ':' || coalesce(rolpassword, ''), ',' ORDER BY rolname))
  FROM pg_authid WHERE rolname LIKE 'lewo%';
SELECT format('SELECT %L, count(*) FROM %I.%I', n.nspname || '.' || c.relname, n.nspname, c.relname)
  FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
 WHERE c.relkind = 'r' AND n.nspname NOT IN ('pg_catalog', 'information_schema')
 ORDER BY 1 \gexec
SQL

cat > "$lewo_work/documents.sql" <<'SQL'
SELECT format('INSERT INTO account_policy.documents (purpose, version, digest, effective_at, locale, source, '
    'applicability, required, approved, controller, contact, operator_id, reason) '
    'VALUES (%L, %L, %L, %L, %L, %L, %L, %L, %L, %L, %L, %L, %L);',
    purpose, version, digest, effective_at, locale, source, applicability, required, approved,
    controller, contact, operator_id, reason)
  FROM account_policy.documents ORDER BY revision;
SQL
```

`state.sql` даёт отпечаток базы: число записей журнала миграций, конец беты, активную версию словаря, имена LOGIN-ролей, хеш списка ролей с хешами паролей и число строк каждой таблицы. По нему сравниваются база до стирания, пробное восстановление и возврат.

## 2. Сосчитать аккаунты

```bash
"${lewo_psql[@]}" < "$lewo_work/accounts.sql" | tee "$lewo_work/accounts-before.txt"
"${lewo_psql[@]}" < "$lewo_work/state.sql" > "$lewo_work/state-before.txt"
grep -E '^(ledger|beta_end|documents|dictionary|logins)\|' "$lewo_work/state-before.txt"
```

Строка `ledger` должна быть `44`: база ещё на старых миграциях. Если там `7`, база уже пересоздана — остановитесь и выясните, кем и когда.

**На `lewo.app` передайте владельцу весь вывод `accounts-before.txt` и дождитесь явного решения о стирании.** Решение должно называть переданные числа. На стенде запишите вывод в журнал.

## 3. Прочитать конец беты и документы стенда

Строка `beta_end` в `state-before.txt` — конец открытой беты, который действует сейчас. Новая база получает из начальной миграции конец `2027-12-30T21:00:00Z` (POL-010). На `lewo.app` владелец продлил бету до этого же момента. Если на проде прочитано другое значение, остановитесь и передайте его владельцу: после стирания оно не сохранится. На стенде запишите значение в журнал.

Строка `documents` — число юридических документов в реестре. На `lewo.app` она должна быть `0` (POL-001). Если нет, остановитесь и передайте вывод владельцу.

На стенде реестр хранит тестовые документы, одобренные только для стенда (OPS-031). Сохраните их как готовые команды вставки:

```bash
"${lewo_psql[@]}" < "$lewo_work/documents.sql" | tee "$lewo_work/documents-before.sql"
```

## 4. Включить обслуживание и остановить запись

**Стенд.** Предупредите, что стенд недоступен, и не отправляйте коммиты в ветку `test` до конца окна: автовыкладка запустит стенд на полпути. Остановите приложение:

```bash
"${lewo_compose[@]}" stop app
```

**Прод.** Включите страницу обслуживания на уровне входящего трафика по [runbook приёмника](https://github.com/artem-alekseenko/config-cherryserver/blob/main/docs/lewo-production-runbook.md). Приостановите таймеры бэкапа и restore drill, дождитесь завершения уже запущенных заданий и остановите приложение:

```bash
systemctl stop lewo-backup.timer lewo-restore-drill.timer
systemctl is-active lewo-backup.service lewo-restore-drill.service || true   # обе строки inactive
"${lewo_compose[@]}" stop app
```

На обоих окружениях сосчитайте аккаунты ещё раз, уже без записи:

```bash
"${lewo_psql[@]}" < "$lewo_work/accounts.sql" > "$lewo_work/accounts-window.txt"
"${lewo_psql[@]}" < "$lewo_work/state.sql" > "$lewo_work/state-window.txt"
diff "$lewo_work/accounts-before.txt" "$lewo_work/accounts-window.txt"
```

Если на проде числа изменились, передайте владельцу новые и снова дождитесь решения.

## 5. Сделать зашифрованную резервную копию

Копия содержит глобальные роли с хешами паролей и всю базу с владельцами и правами. Штатный бэкап прода и pre-release backup `lewo-release.yml` сохраняют базу без ролей (`--no-owner`), для возврата они не подходят.

```bash
"${lewo_compose[@]}" exec -T postgres pg_dumpall -U lewo_migrate \
  --globals-only --quote-all-identifiers </dev/null > "$lewo_work/globals.sql"
"${lewo_compose[@]}" exec -T postgres pg_dump -U lewo_migrate -d lewo \
  --format=custom --quote-all-identifiers </dev/null > "$lewo_work/lewo.dump"
test -s "$lewo_work/globals.sql"
test -s "$lewo_work/lewo.dump"
(cd "$lewo_work" && sha256sum globals.sql lewo.dump > SHA256SUMS)

test ! -e "$lewo_key"                          # путь задан в разделе 1
openssl rand -hex 32 > "$lewo_key"
for lewo_file in globals.sql lewo.dump; do
  openssl enc -aes-256-cbc -pbkdf2 -iter 100000 -salt -pass "file:$lewo_key" \
    -in "$lewo_work/$lewo_file" -out "$lewo_work/$lewo_file.enc"
done
(cd "$lewo_work" && sha256sum globals.sql.enc lewo.dump.enc > SHA256SUMS.enc)
rm "$lewo_work/globals.sql" "$lewo_work/lewo.dump"
```

Параметры шифрования те же, что у [`restore-test.sh`](../scripts/restore-test.sh). Скопируйте `*.enc`, `SHA256SUMS` и `SHA256SUMS.enc` с хоста на рабочую машину. Ключ храните отдельно от зашифрованных файлов, например в менеджере паролей владельца, и не передавайте его в аргументах команд. Незашифрованный дамп на хосте не остаётся: дальше он расшифровывается только во временные каталоги.

## 6. Проверить пробным восстановлением

Функция ниже расшифровывает копию в каталог и восстанавливает её в существующий пустой том. Её же использует путь назад. Восстановление повторяет проверенную процедуру [обновления PostgreSQL](postgresql-19-server-upgrade.md#3-восстановить-в-пустой-кластер-новой-версии): из глобального дампа удаляется ровно одна команда создания bootstrap-пользователя `lewo_migrate`, его пароль восстанавливает `ALTER ROLE` из того же дампа.

```bash
lewo_restore_into() {
  local volume=$1 container=$2 dir=$3 file attempt
  mkdir "$dir"
  (cd "$lewo_work" && sha256sum -c SHA256SUMS.enc)
  for file in globals.sql lewo.dump; do
    openssl enc -d -aes-256-cbc -pbkdf2 -iter 100000 -pass "file:$lewo_key" \
      -in "$lewo_work/$file.enc" -out "$dir/$file"
  done
  (cd "$dir" && sha256sum -c "$lewo_work/SHA256SUMS")
  awk '
    $0 == "CREATE ROLE \"lewo_migrate\";" { skipped++; next }
    { print }
    END { if (skipped != 1) exit 1 }
  ' "$dir/globals.sql" > "$dir/globals.restore.sql"
  openssl rand -hex 32 > "$dir/bootstrap-password"
  docker run -d --rm --name "$container" --network none --label "lewo-031-run=$lewo_work" \
    -e POSTGRES_USER=lewo_migrate -e POSTGRES_DB=postgres \
    -e POSTGRES_PASSWORD_FILE=/run/secrets/bootstrap-password \
    --mount "type=bind,src=$dir/bootstrap-password,dst=/run/secrets/bootstrap-password,readonly" \
    --mount "type=volume,src=$volume,dst=/var/lib/postgresql" \
    "$lewo_pg_image" >/dev/null
  for attempt in {1..30}; do
    docker exec "$container" pg_isready -h 127.0.0.1 -U lewo_migrate -d postgres >/dev/null && break
    sleep 2
  done
  docker exec "$container" pg_isready -h 127.0.0.1 -U lewo_migrate -d postgres
  docker exec -i "$container" psql -X -v ON_ERROR_STOP=1 \
    -U lewo_migrate -d postgres < "$dir/globals.restore.sql"
  docker exec -i "$container" pg_restore --exit-on-error --create \
    -U lewo_migrate -d postgres < "$dir/lewo.dump"
  docker exec "$container" vacuumdb -U lewo_migrate --dbname=lewo --analyze-in-stages
  docker exec -i "$container" psql -X -At -v ON_ERROR_STOP=1 \
    -U lewo_migrate -d lewo < "$lewo_work/state.sql" > "$dir/state.txt"
  rm "$dir/globals.sql" "$dir/globals.restore.sql" "$dir/lewo.dump" "$dir/bootstrap-password"
}
```

Контейнер и том пробного восстановления получают метку `lewo-031-run` со значением `$lewo_work`. Удаляются только контейнер и том, у которых эта метка совпадает с каталогом текущей сессии, то есть созданные этим разделом. Функция уборки ниже проверяет метку перед каждым удалением; при повторном запуске раздела её нужно определить снова.

```bash
lewo_trial="lewo-031-trial-$lewo_env"
lewo_trial_cleanup() {
  local container_owner='{{index .Config.Labels "lewo-031-run"}}'
  local volume_owner='{{index .Labels "lewo-031-run"}}'
  if [ "$(docker container inspect --format "$container_owner" "$lewo_trial" 2>/dev/null)" = "$lewo_work" ]; then
    docker rm -f "$lewo_trial" >/dev/null
  fi
  if [ "$(docker volume inspect --format "$volume_owner" "$lewo_trial" 2>/dev/null)" = "$lewo_work" ]; then
    docker volume rm "$lewo_trial" >/dev/null
  fi
  if docker container inspect "$lewo_trial" >/dev/null 2>&1 ||
    docker volume inspect "$lewo_trial" >/dev/null 2>&1; then
    printf 'Контейнер или том %s остался, проверьте метку lewo-031-run\n' "$lewo_trial" >&2
    return 1
  fi
}
```

У контейнера метка лежит в `.Config.Labels`, у тома — в `.Labels`, поэтому шаблоны разные. `docker rm -f` останавливает контейнер и дожидается его удаления, так что том уже не занят. Последняя проверка подтверждает, что после уборки не осталось ни контейнера, ни тома с этим именем.

Восстановите копию во временный том с собственным именем. Если том или контейнер с таким именем уже есть, это чужие или оставшиеся от другой сессии ресурсы: раздел останавливается и ничего не удаляет.

```bash
if docker volume inspect "$lewo_trial" >/dev/null 2>&1 ||
  docker container inspect "$lewo_trial" >/dev/null 2>&1; then
  printf 'Том или контейнер %s уже существует, ничего не удаляю\n' "$lewo_trial" >&2
  exit 1
fi
docker volume create --label "lewo-031-run=$lewo_work" "$lewo_trial" >/dev/null
lewo_restore_into "$lewo_trial" "$lewo_trial" "$lewo_work/trial"
diff "$lewo_work/state-window.txt" "$lewo_work/trial/state.txt"
lewo_trial_cleanup
```

`diff` не должен ничего вывести: совпали журнал миграций, конец беты, документы, активный словарь, роли с паролями и число строк каждой таблицы.

**FM-002.** Если любая команда завершилась ошибкой или `diff` что-то вывел, стирание не начинается. Старая база остаётся. Действуйте по тому, где остановился раздел:

- **На проверке имени.** Ничего не удаляйте. Выясните, чей это том или контейнер, и передайте вывод `docker volume inspect "$lewo_trial"` и `docker container inspect "$lewo_trial"` владельцу.
- **После `docker volume create`.** Откройте новую сессию по разделу 1 с прежним `lewo_work`, задайте `lewo_trial` и `lewo_trial_cleanup` из этого раздела и выполните `lewo_trial_cleanup`. Затем удалите каталог `$lewo_work/trial` с возможными расшифрованными файлами.

Затем выясните причину и сделайте новую копию с раздела 5 в новом каталоге `lewo_work`. Перед этим перенесите прежний ключ к прежней копии: `mv "$lewo_key" "$lewo_work/"`. Чтобы продолжить работу старого окружения, запустите приложение (`"${lewo_compose[@]}" up -d --no-deps app`) и на проде снимите обслуживание и включите таймеры.

## 7. Стереть только именованный том

С этого шага старые данные есть только в резервной копии. Ещё раз сверьте `echo "$lewo_env $lewo_volume"`.

На проде, если стек запускает systemd-юнит `lewo.service`, сначала остановите его, иначе он поднимет контейнеры снова. Затем на обоих окружениях:

```bash
"${lewo_compose[@]}" down
docker ps -a --filter "volume=$lewo_volume" --format '{{.Names}}'
```

`down` без `-v` удаляет контейнеры проекта и оставляет тома. Вторая команда должна ничего не вывести. Если она выводит контейнер, остановитесь и выясните, чей он.

```bash
docker volume rm "$lewo_volume"
docker volume create "$lewo_volume"   # только для внешнего тома, см. раздел 1
```

Если в разделе 1 у тома были метки `com.docker.compose.*`, пустой том создаст Compose при выкладке, и вторую команду не выполняйте. Тома стенда ([Compose стенда](../isolated-test/compose.yaml)) и прода (`external: true` в `compose.yml.j2` из `config-cherryserver`) внешние, их создаёте вы.

**Только прод.** Запустите на пустом томе один сервис `postgres` из прежнего Compose и проверьте бэкап, который `lewo-release.yml` сделает перед выкладкой:

```bash
"${lewo_compose[@]}" up -d --wait --no-deps postgres
"${lewo_psql[@]}" -c "SELECT count(*) FROM pg_namespace WHERE nspname = 'identity_access'" </dev/null   # 0: база пустая
systemctl start lewo-backup.service
jq -e '.status == "success"' /srv/apps/lewo/backup/reports/latest.json
```

Не запускайте `lewo.service` и `compose up` без `--no-deps postgres`. Они поднимут прежний образ, и его `migrate` применит старые миграции к пустой базе. После этого новый `migrate` остановится (FM-001), и стирание придётся повторить. Если бэкап не прошёл, не сливайте PR выпуска: передайте вывод `journalctl -u lewo-backup.service` владельцу или вернитесь по разделу 12.

## 8. Выложить новый образ: миграции, роли LOGIN, каталог

Новая база пустая. Выкладка создаёт её с паролем `lewo_migrate` из прежних секретов окружения, применяет семь начальных миграций (`migrate`), создаёт LOGIN-роли приложения ([`grant-local-logins.sh`](../postgres/grant-local-logins.sh), шаг `login-roles`), публикует каталог языков версии 2 (`catalogue-import`) и запускает приложение с проверкой `/live` и `/ready`. Пароли и ключи в `secrets/` не меняйте.

В новой базе ещё нет LOGIN-ролей словаря, поэтому приложение с включённым флагом словаря не пройдёт проверку. Перед выкладкой выключите флаг:

- **Стенд.** В `/srv/apps/lewo-isolated-test/secrets/vocabulary.env` задайте `LEWO_VOCABULARY_ENABLED=false`, адреса оставьте. Затем выложите новый образ по [шагу 3 выкладки стенда](../isolated-test/release-runbook.md#3-обновить-приложение-стенда) с digest нового образа.
- **Прод.** Выключение флага и выпуск — изменения в `config-cherryserver`, каждое с одобрения владельца. Сливайте PR выпуска только после раздела 7, когда пустой `postgres` работает и проверочный бэкап прошёл: push в `main` сразу запускает выкладку через приёмник. Выкладка делает pre-release backup пустой базы и проходит полную последовательность PostgreSQL, `migrate`, `login-roles`, `catalogue-import`, `release-state` и приложение. Если выкладка остановилась на любом шаге, страница обслуживания остаётся включённой: передайте вывод владельцу или вернитесь по разделу 12. Автоматический откат по digest здесь не применяется: прежний образ на новой базе не запустится, путь назад — раздел 12.

Если выкладка нового образа случайно запустилась до стирания, `migrate` остановится, ничего не изменив (FM-001). Тогда база не тронута: верните прежний образ обычным откатом окружения.

Проверьте новую базу. Сессия из раздела 1 подходит: после выкладки `compose ps -q postgres` указывает на новый контейнер. На стенде сначала задайте digest нового образа: `export LEWO_ISOLATED_IMAGE_DIGEST=<digest нового образа>`.

```bash
"${lewo_psql[@]}" <<'SQL' | tee "$lewo_work/new-database.txt"
SELECT 'ledger', count(*) FROM public._sqlx_migrations;
SELECT 'catalogue', catalogue_version, status, encode(content_digest, 'hex')
  FROM language_profile.language_catalogue_versions ORDER BY catalogue_version;
SELECT 'options', count(*) FROM language_profile.language_option_revisions WHERE catalogue_version = 2;
SELECT 'experiment', experiment_id, experiment_version, status FROM onboarding.experiment_configurations;
SELECT 'beta_end', to_char(to_timestamp(ends_at / 1000000.0) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
  FROM account_policy.beta_revisions ORDER BY revision DESC LIMIT 1;
SELECT 'logins', string_agg(rolname, ',' ORDER BY rolname) FROM pg_roles WHERE rolcanlogin AND rolname LIKE 'lewo%login';
SQL
"${lewo_psql[@]}" < "$lewo_work/accounts.sql" | tee "$lewo_work/accounts-after.txt"
```

Ожидается: `ledger|7`; одна версия каталога `2`, `active`, digest `247776e6fa7d11466b9657c7a2db66b0b9c57e394233ae6f12400b4dfbb92757`; `options|5`; эксперимент `language-profile-onboarding-layout` в статусе `draft`; `beta_end|2027-12-30T21:00:00Z`; LOGIN-роли приложения из строки `logins` файла `state-before.txt` без трёх ролей словаря, которые создаёт раздел 10. На стенде это шесть ролей `lewo_account_policy_admin_login`, `lewo_account_policy_runtime_login`, `lewo_catalogue_publisher_login`, `lewo_identity_access_login`, `lewo_language_profile_login`, `lewo_onboarding_login`. Все счётчики аккаунтов `0`. Версию каталога, digest, число вариантов и строку эксперимента проверяет и `release-state` прода по значениям, закреплённым в `config-cherryserver`.

## 9. Вернуть тестовые документы стенда

Только на стенде. Если файл `documents-before.sql` из раздела 3 не пуст, вставьте те же документы от имени роли администрирования политики. Она имеет право вставки в реестр (POL-025):

```bash
{ echo 'BEGIN;'; echo 'SET LOCAL ROLE lewo_account_policy_admin;'
  cat "$lewo_work/documents-before.sql"; echo 'COMMIT;'; } | "${lewo_psql[@]}"
"${lewo_psql[@]}" < "$lewo_work/documents.sql" > "$lewo_work/documents-after.sql"
diff "$lewo_work/documents-before.sql" "$lewo_work/documents-after.sql"
```

`diff` не должен ничего вывести. Если до стирания документов не было, реестр стенда остаётся пустым, и вход на стенде заканчивается ответом `policy_unavailable` (POL-012), как и до окна, если на стенде не включён [предпросмотр](closed-preview-runbook.md). На проде документы не вставляются никогда.

## 10. Загрузить словарь и частотные данные

Выполните пункты 6–11 раздела [«Сброс базы стенда»](knowledge-import-runbook.md#сброс-базы-стенда) runbook импорта. На проде те же шаги выполняются с Compose прода вместо `"$lewo_compose_step"`, каждый шаг — с отдельного одобрения владельца:

1. Создайте три LOGIN-роли словаря по [разделу 1](knowledge-import-runbook.md#1-подготовить-окружение) runbook импорта с теми же паролями, что в адресах файла окружения: на стенде `vocabulary.env`, на проде файл окружения из `config-cherryserver`. Тогда адреса менять не нужно.
2. Проверьте закреплённые файлы командой `sha256sum -c SHA256SUMS` в обоих каталогах.
3. Импортируйте снимок по [правилу 6](knowledge-import-runbook.md#импорт-по-правилу-6) с меткой `enwiktionary-2026-10-01-r6`.
4. Сверьте отчёт импорта с отчётом `r6`, сделанным на старой базе стенда и прода в фиче 030. Активируйте версию, только если совпали: 11 121 531 строка, 210 пакетов, SHA-256 `5ff2c072…`; `en` — 1 881 477 entry senses; переводы `ru` — 142 845, `sr-Cyrl` — 24 025, `sr-Latn` — 33 877; других языков с переводами нет. Если числа отличаются, не активируйте и передайте отчёт владельцу.
5. Активируйте. Строки `superseded` не будет: прежней версии в новой базе нет. Запрос `SELECT count(*) FROM knowledge.lexemes WHERE search_key IS NULL` должен вернуть `0`.
6. Загрузите оба частотных источника ([раздел 6.2](knowledge-import-runbook.md#62-загрузить-источники-frequency)), выполните `rank` и проверьте `queue` и `coverage` (разделы 6.3–6.5). У `rank` ожидается 995 252 размещённых и 493 215 свёрнутых единиц, как на старой базе.
7. Выполните запрос [`language-leftovers.sql`](../scripts/language-leftovers.sql) по разделу [«Данные на других языках»](knowledge-import-runbook.md#данные-на-других-языках). Все семь счётчиков должны быть `0` (AC-US3-002).
8. Включите флаг словаря ([раздел 7](knowledge-import-runbook.md#7-включить-флаг)): на стенде верните `LEWO_VOCABULARY_ENABLED=true` и перезапустите приложение командой `"${lewo_compose[@]}" up -d --no-deps app`, на проде — изменением в `config-cherryserver`.

Сохраните выводы `import`, `activate`, `frequency`, `rank`, `queue`, `coverage` и запроса остатков в `$lewo_work`.

## 11. Проверить окружение

Запишите результат каждой проверки в журнал.

- `curl -fsS "http://127.0.0.1:$lewo_port/live"` и `curl -fsS "http://127.0.0.1:$lewo_port/ready"` отвечают `200`, как и `https://test.lewo.app/ready` или `https://lewo.app/ready` снаружи.
- Раздел 8: журнал миграций, каталог, эксперимент и конец беты `2027-12-30T21:00:00Z` (AC-US3-001) совпали с ожидаемыми. Строка `logins` из `"${lewo_psql[@]}" < "$lewo_work/state.sql"` равна строке из `state-before.txt`.
- Раздел 10: отчёт импорта равен отчёту `r6`, все счётчики остатков `0`.
- **Стенд.** Откройте `test.lewo.app` в браузере, где осталась сессия аккаунта со старой базы. Приложение должно провести через вход и онбординг заново, без ошибки и без старых данных. Проверьте вход по [шагу 4 выкладки стенда](../isolated-test/release-runbook.md#4-проверить-google-вход-после-выкладки), создайте профиль, найдите `dog` и сохраните слово.
- **Прод.** Сайт закрыт [предпросмотром](closed-preview-runbook.md): без пароля видна только его страница, с паролем открывается приложение, и вход работает без юридических документов (POL-009). Проверьте страницу по разделу 4 того runbook, затем войдите, создайте профиль и найдите `dog`. Включите таймеры, запустите бэкап и restore drill и убедитесь, что оба прошли:

  ```bash
  systemctl start lewo-backup.service lewo-restore-drill.service
  systemctl is-failed lewo-backup.service lewo-restore-drill.service || true   # обе строки не failed
  systemctl start lewo-backup.timer lewo-restore-drill.timer
  ```

  Restore drill сверяет роли со списком в `restore-drill.sh` в `config-cherryserver`. Начальные миграции создают те же роли, что и старые, поэтому список менять не нужно. Если drill не прошёл из-за ролей, передайте вывод владельцу. Затем снимите страницу обслуживания и обновите [отметку о выкладке](production-image-release.md#отметка-о-подтверждённой-выкладке), если её не обновил CI.

Только на стенде и один раз: отрепетируйте путь назад (раздел 12), затем снова выполните разделы 7–11. Так проверяется возврат, прежде чем пересоздавать прод.

## 12. Путь назад (FM-003)

Если новое окружение не прошло проверки и быстро исправить причину нельзя, прежний образ и восстановленная копия запускаются вместе. Прежний образ на новой базе и новый образ на старой базе не работают. Данные возвращаются на момент копии из раздела 5. Страница обслуживания прода остаётся включённой до конца проверок.

1. Остановите окружение, как в разделе 7: на проде при необходимости `systemctl stop lewo.service`, затем `"${lewo_compose[@]}" down` и проверка `docker ps -a --filter "volume=$lewo_volume"`, которая должна ничего не вывести.
2. Сотрите новую базу и восстановите копию в пустой том с тем же именем:

   ```bash
   docker volume rm "$lewo_volume"
   docker volume create "$lewo_volume"
   lewo_restore_into "$lewo_volume" "lewo-031-back-$lewo_env" "$lewo_work/back"
   diff "$lewo_work/state-window.txt" "$lewo_work/back/state.txt"
   docker stop "lewo-031-back-$lewo_env"
   ```

   Если сессия прервалась, откройте новую по разделу 1 через блок возобновления: он берёт образы из `images.txt` и не обращается к контейнерам. Затем определите функцию `lewo_restore_into` из раздела 6. Ключ лежит в `$lewo_key`; если его нет на хосте, верните его туда из менеджера паролей с режимом `0600`. `diff` не должен ничего вывести.
3. Запустите на восстановленном томе только сервис `postgres` из Compose окружения и сверьте базу ещё раз, уже через Compose:

   ```bash
   "${lewo_compose[@]}" up -d --wait --no-deps postgres
   "${lewo_psql[@]}" < "$lewo_work/state.sql" > "$lewo_work/back/state-compose.txt"
   diff "$lewo_work/state-window.txt" "$lewo_work/back/state-compose.txt"
   ```

   На стенде `LEWO_ISOLATED_IMAGE_DIGEST` перед этим должен быть digest прежнего образа: `export LEWO_ISOLATED_IMAGE_DIGEST="${lewo_old_image##*@sha256:}"`. На проде работающий `postgres` нужен `lewo-release.yml`: перед выкладкой он делает pre-release backup восстановленной базы через `lewo-backup.service`. Не запускайте `lewo.service` и полный `compose up`, пока Compose прода ещё указывает на новый образ: его `migrate` остановится на старом журнале (FM-001), а приложение не запустится.
4. Выложите прежний образ из `images.txt`. **Стенд:** верните сохранённый `vocabulary.env.before` в `/srv/apps/lewo-isolated-test/secrets/vocabulary.env` с режимом `0600` и выложите прежний digest по [шагу 3 выкладки стенда](../isolated-test/release-runbook.md#3-обновить-приложение-стенда). **Прод:** с одобрения владельца верните прежние `lewo_app_image` и флаг словаря в `config-cherryserver` и выложите их по [runbook приёмника](https://github.com/artem-alekseenko/config-cherryserver/blob/main/docs/lewo-production-runbook.md). `migrate` прежнего образа находит свой журнал и применяет 0 миграций, LOGIN-роли и каталог уже на месте. Страница обслуживания прода остаётся включённой.
5. Проверьте `/live` и `/ready`, затем снова выполните `accounts.sql` и `state.sql`: `ledger` равен `44`, остальное совпадает с `state-window.txt`. На проде только после этих проверок включите таймеры, снимите страницу обслуживания и обновите [отметку о выкладке](production-image-release.md#отметка-о-подтверждённой-выкладке) на ревизию прежнего образа.

После исправления причины пересоздание повторяется с раздела 2 с новой копией.

## Хранение копий

- Копия окна (`*.enc`, `SHA256SUMS*` и ключ) хранится до срока, который назначит владелец после успешных проверок, затем удаляется вместе с ключом и каталогом `lewo_work`.
- Стирание удаляет аккаунты, сохранённые слова, записи согласий и отметки удалённых аккаунтов. Прежние зашифрованные бэкапы прода хранят эти данные до конца их обычного срока хранения. Ни копия окна, ни прежний бэкап не восстанавливаются в новое окружение. Единственное исключение — путь назад по разделу 12, который возвращает прежний образ вместе с копией.

## Журнал окна

Скопируйте таблицу в журнал и заполните её для каждого окружения.

| Шаг | Время (UTC) | Результат | Файл вывода |
|---|---|---|---|
| Одобрение окна, кто и когда | | | |
| Прежний образ и образ PostgreSQL | | | `images.txt` |
| Аккаунты до окна и решение владельца | | | `accounts-before.txt` |
| Конец беты, число документов | | | `state-before.txt`, `documents-before.sql` |
| Обслуживание включено, запись остановлена | | | `accounts-window.txt` |
| Копия зашифрована и вынесена с хоста | | | `SHA256SUMS.enc` |
| Пробное восстановление, `diff` пуст | | | `trial/state.txt` |
| Том стёрт | | | |
| Новый образ выложен, проверка базы | | | `new-database.txt`, `accounts-after.txt` |
| Документы стенда вставлены | | | `documents-after.sql` |
| `import`, `activate`, `rank`, остатки | | | |
| Проверки раздела 11 | | | |
| Путь назад (только репетиция на стенде) | | | `back/state.txt` |
