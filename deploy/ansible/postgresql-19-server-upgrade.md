# Мажорное обновление PostgreSQL для LEWO на сервере

Сейчас все базы LEWO на сервере работают на PostgreSQL 19.0. Прод `lewo.app` (Compose-проект `lewo-production`, том `lewo-production-postgres-data-pg19`) сразу запустился на 19 при первом релизе 2026-11-29. Тестовый стенд `test.lewo.app` 2026-11-29 перенесён с 18.4 на 19.0 по этой процедуре в том `lewo-isolated-test-stand-postgres-data-pg19`; старый том 18 после проверки удалён.

Документ описывает общую процедуру следующего мажорного обновления, например 19 → 20. Каталог данных новой мажорной версии несовместим со старым, поэтому переезд выполняется логическим восстановлением в отдельный том, а старый том остаётся для отката. Ниже `<цель>` — закреплённый образ новой версии вида `postgres:20.x@sha256:…`, `<новый-том>` — имя нового тома. [Документация PostgreSQL об обновлении кластера](https://www.postgresql.org/docs/current/upgrading.html)

Команды дампа и восстановления проверены переносом 18.7 → 19.0 в локальных контейнерах и переносом стенда 18.4 → 19.0 на сервере. Данные, владельцы, членство в ролях, права и вход с прежними паролями сохранились.

## 1. Подготовить релиз и окно

- В `config-cherryserver` подготовьте изменение `ansible/inventory/production/group_vars/web/lewo.yml`: в `lewo_postgres_image` укажите `<цель>`, как в [Compose LEWO](../compose.yaml). Этот pin попадёт и в `LEWO_POSTGRES_IMAGE` для restore drill.
- В `ansible/roles/lewo_app/templates/compose.yml.j2` сохраните ключ `postgres-data` и точку монтирования `/var/lib/postgresql`. Укажите `external: true` и `name: <новый-том>`. Тогда финальный Compose потребует, чтобы целевой том уже существовал. Используйте прежний образ приложения, если он прошёл репетицию на новой версии.
- Сохраните текущий Compose, `secrets/runtime.env`, метаданные релиза и конфигурацию nginx в закрытой копии для отката. Проверьте свободное место для старого тома, нового тома и дампов, а также запас времени по результатам репетиции.
- Проверьте штатный бэкап и доступ к его ключу. Включите режим обслуживания на уровне входящего трафика. Остановите приложение и другие источники записи на всё окно. Приостановите таймеры `lewo-backup.timer` и `lewo-restore-drill.timer` и дождитесь завершения уже запущенных заданий. Старый `postgres` оставьте работающим: релизный playbook делает зашифрованный pre-release backup через `exec postgres` до перезапуска `lewo.service`.

## 2. Снять дампы на остановленных записях

Выполняйте в Bash на сервере с правами на Docker и доступом к `/srv/apps/lewo`. Каталог `/root` здесь служит закрытым местом для временных файлов. Дамп ролей содержит хеши паролей; любая копия за пределами этого каталога должна быть зашифрована. Перед запуском прочитайте раздел «Ловушки».

```bash
set -euo pipefail
umask 077
lewo_root=/srv/apps/lewo
lewo_work="$(mktemp -d /root/lewo-pg-upgrade.XXXXXX)"
lewo_compose=(docker compose --env-file "$lewo_root/secrets/runtime.env"
  --file "$lewo_root/compose.yml")
lewo_target_image='<цель>'
lewo_target_volume='<новый-том>'
lewo_restore_container=lewo-pg-upgrade-migration
lewo_bootstrap_role=lewo_migrate

lewo_source_id="$("${lewo_compose[@]}" ps -q postgres)"
test -n "$lewo_source_id"
docker inspect --format '{{range .Mounts}}{{if eq .Destination "/var/lib/postgresql"}}{{println .Name}}{{end}}{{end}}' "$lewo_source_id"
"${lewo_compose[@]}" exec -T postgres psql -X -U lewo_migrate -d lewo \
  -v ON_ERROR_STOP=1 -c 'SHOW server_version' -c '\l' -c '\db' -c '\dx' </dev/null
```

Сверьте исходный том и версию. Пример переносит пользовательскую базу `lewo`. Если появились другие пользовательские базы, нестандартные tablespaces или расширения, учтите их в репетиции. Bootstrap-суперпользователь исходного и целевого кластера должен быть одним и тем же — `lewo_migrate`. С другим пользователем PostgreSQL отклоняет восстановление членства в ролях, где в дампе указан `GRANTED BY lewo_migrate`.

```bash
"${lewo_compose[@]}" stop app
"${lewo_compose[@]}" exec -T postgres pg_dumpall -U lewo_migrate \
  --globals-only --quote-all-identifiers </dev/null > "$lewo_work/globals.sql"
"${lewo_compose[@]}" exec -T postgres pg_dump -U lewo_migrate -d lewo \
  --format=custom --quote-all-identifiers </dev/null > "$lewo_work/lewo.dump"
test -s "$lewo_work/globals.sql"
test -s "$lewo_work/lewo.dump"
(cd "$lewo_work" && sha256sum globals.sql lewo.dump > SHA256SUMS)
```

Сохраните зашифрованную копию обоих файлов и контрольных сумм до переключения. Штатный `lewo-backup.service` сохраняет дамп базы с `--no-owner`, без глобальных ролей; для переезда нужны также роли, владельцы объектов и ACL из дампа выше. [Документация pg_dumpall](https://www.postgresql.org/docs/current/app-pg-dumpall.html)

Перед сменой версии снимите снимок состояния для сверки (раздел 3) с исходного кластера.

## 3. Восстановить в пустой кластер новой версии

Убедитесь, что целевой том и временный контейнер отсутствуют. Для повтора после неудачи используйте новый пустой том. Из копии SQL удалите ровно одну команду создания уже существующего bootstrap-пользователя и сохраните `ALTER ROLE`, который восстанавливает его атрибуты и хеш пароля. [Примечания к восстановлению pg_dumpall](https://www.postgresql.org/docs/current/app-pg-dumpall.html#APP-PG-DUMPALL-NOTES)

```bash
(cd "$lewo_work" && sha256sum -c SHA256SUMS)
if docker volume inspect "$lewo_target_volume" >/dev/null 2>&1 ||
  docker container inspect "$lewo_restore_container" >/dev/null 2>&1; then
  printf 'Целевой том или временный контейнер уже существует\n' >&2
  exit 1
fi

awk '
  $0 == "CREATE ROLE \"lewo_migrate\";" { skipped++; next }
  { print }
  END { if (skipped != 1) exit 1 }
' "$lewo_work/globals.sql" > "$lewo_work/globals.restore.sql"

docker pull "$lewo_target_image"
openssl rand -hex 32 > "$lewo_work/bootstrap-password"
docker volume create "$lewo_target_volume" >/dev/null
docker run -d --rm --name "$lewo_restore_container" --network none \
  -e "POSTGRES_USER=$lewo_bootstrap_role" \
  -e POSTGRES_DB=postgres \
  -e POSTGRES_PASSWORD_FILE=/run/secrets/bootstrap-password \
  --mount "type=bind,src=$lewo_work/bootstrap-password,dst=/run/secrets/bootstrap-password,readonly" \
  --mount "type=volume,src=$lewo_target_volume,dst=/var/lib/postgresql" \
  "$lewo_target_image" >/dev/null

for lewo_attempt in {1..30}; do
  if docker exec "$lewo_restore_container" pg_isready -h 127.0.0.1 \
    -U "$lewo_bootstrap_role" -d postgres >/dev/null; then break; fi
  sleep 2
done
docker exec "$lewo_restore_container" pg_isready -h 127.0.0.1 \
  -U "$lewo_bootstrap_role" -d postgres

docker exec -i "$lewo_restore_container" psql -X -v ON_ERROR_STOP=1 \
  -U "$lewo_bootstrap_role" -d postgres < "$lewo_work/globals.restore.sql"
docker exec -i "$lewo_restore_container" pg_restore --exit-on-error --create \
  -U "$lewo_bootstrap_role" -d postgres < "$lewo_work/lewo.dump"
docker exec "$lewo_restore_container" vacuumdb -U "$lewo_bootstrap_role" \
  --dbname=lewo --analyze-in-stages
```

Сверьте с исходным кластером одним и тем же запросом: роли с хешами паролей, членство, владельцев и ACL базы, схем, таблиц и функций, политики RLS, default privileges, значения последовательностей и количество строк каждой таблицы. Списки прав сравнивайте без учёта порядка (см. «Ловушки»). Проверьте вход всех LOGIN-ролей со штатными паролями по TCP внутри временного контейнера. Сверьте роли из дампа со списком, который создаёт `ansible/roles/lewo_app/files/restore-drill.sh` в `config-cherryserver`; если миграции добавили роль, добавьте её туда до переключения. При любом расхождении оставьте старый кластер источником данных и остановите переключение. [Документация pg_restore](https://www.postgresql.org/docs/current/app-pgrestore.html)

## 4. Переключить и проверить

1. Остановите временный контейнер командой `docker stop "$lewo_restore_container"`. Именованный том останется. Старый сервис `postgres` по-прежнему нужен для pre-release backup.
2. Примените согласованное изменение в `config-cherryserver` через `ansible/playbooks/lewo-release.yml` с `--limit cherryserver_01` и `-e lewo_release_approved=true`. Сначала `--check`, затем apply, по `docs/lewo-production-runbook.md`. Штатная последовательность запуска — PostgreSQL, миграции, LOGIN-роли, импорт каталога, проверка состояния релиза и приложение.
3. Подтвердите фактическое подключение `postgres` к `<новый-том>`, новую версию и успешное завершение `migrate`, `login-roles`, `catalogue-import` и `release-state`. Проверьте `http://127.0.0.1:18081/live` и `/ready` на сервере и `https://lewo.app/ready` снаружи.
4. Включите таймеры обратно, запустите `lewo-backup.service` и `lewo-restore-drill.service` и убедитесь, что оба прошли. Сохраните старый том и артефакты переключения на согласованный срок отката, затем удалите их.

Для стенда `test.lewo.app` шаги те же с его именами: контейнер `lewo-isolated-test-stand-postgres-1`, Compose `/srv/apps/lewo-isolated-test/deploy/isolated-test/compose.yaml` и помощник `/srv/apps/lewo-isolated-test/deploy/compose-step.sh`. Помощник требует `LEWO_ISOLATED_IMAGE_DIGEST` текущего приложения стенда (64 символа без `sha256:`). Обновите тот же файл в [Compose стенда](../isolated-test/compose.yaml), иначе следующая выкладка вернёт старый том.

## Ловушки

- **`compose exec` съедает стандартный ввод.** Если скрипт передан на сервер как `ssh host 'sudo bash -s' < script.sh`, то первый `docker compose exec` (и `compose-step.sh exec`) читает остаток скрипта как свой ввод. Оставшиеся команды молча не выполняются, а скрипт завершается с кодом 0. Копируйте скрипт на сервер файлом и запускайте `bash script.sh </dev/null` либо добавляйте `</dev/null` к каждому `exec`, которому не нужен ввод.
- **Новая версия может записать те же права в другом порядке.** После 18 → 19 список ACL базы `lewo` содержал те же семь грантов, но в ином порядке, и построчное сравнение `datacl::text` дало ложное расхождение. Сравнивайте ACL как отсортированный набор, например `(select string_agg(e::text, ',' order by e::text) from unnest(datacl) e)`, и так же для `nspacl`, `relacl`, `proacl` и `defaclacl`.

## Откат

До открытия записи остановите приложение и новый PostgreSQL, восстановите сохранённые Compose, `runtime.env`, метаданные и nginx-конфигурацию. Запустите прежний образ PostgreSQL с прежним томом, затем прежний релиз приложения. Сверьте том, версию БД и готовность приложения перед снятием режима обслуживания. `lewo-rollback.yml` меняет образ приложения и не переключает том базы.

После записей в новый кластер вернуться на старый том можно только по отдельно согласованному плану с учётом изменений, сделанных после переключения. Сохраните оба тома и бэкапы. `docker compose down -v` для этой операции не используется.

## Отдельная база Temporal

PostgreSQL из `config-cherryserver` обслуживает только приложение. Серверный Temporal использует собственный Compose и две базы `temporal` и `temporal_visibility`. Если этот стек развёрнут, переносите его в отдельное окно: остановите писателей, восстановите обе базы в отдельный том, примените схему Temporal перед запуском Server и проверьте mTLS, namespace и видимость workflow до возобновления работы. [Конфигурация и порядок обновления Temporal](README.md#postgresql-19-migration)
