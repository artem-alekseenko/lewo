# Переход серверного LEWO на PostgreSQL 19

В серверном репозитории `config-cherryserver` инвентарь приложения LEWO задаёт PostgreSQL 18.7. Compose-проект `lewo-production` использует сервис `postgres`, базу `lewo` и том `lewo-production-postgres-data`. Версию и наличие экземпляра проверьте на сервере перед работой. Если приложение ещё не развёрнуто и старого кластера нет, для первого релиза достаточно подготовить чистый том и указать PostgreSQL 19 в инвентаре. Ветки ниже для дампа и отката относятся к существующей базе.

Переезд выполняется логическим восстановлением в отдельный том. Это смена мажорной версии, поэтому на PostgreSQL 19 нужен новый каталог данных. Команды создания дампов и восстановления проверены с 18.7 → 19.0 в локальных контейнерах. Проверка подтвердила сохранение данных, владельцев, членства в ролях и вход с прежними паролями. До переключения отрепетируйте процедуру на копии серверного бэкапа и измерьте продолжительность окна. [Документация PostgreSQL об обновлении кластера](https://www.postgresql.org/docs/19/upgrading.html)

## 1. Подготовить релиз и окно

- В `config-cherryserver` подготовьте изменение `ansible/inventory/production/group_vars/web/lewo.yml`. В `lewo_postgres_image` укажите `postgres:19.0@sha256:4ea94de574c17f0372722806c949757050fbb1cd7648410fe45d6bba275cc00e`, как в [Compose LEWO](../compose.yaml). Этот pin попадёт и в `LEWO_POSTGRES_IMAGE` для restore drill.
- В `ansible/roles/lewo_app/templates/compose.yml.j2` сохраните ключ `postgres-data` и точку монтирования `/var/lib/postgresql`. Задайте этому тому `external: true` и `name: lewo-production-postgres-data-pg19`. Тогда финальный Compose потребует, чтобы целевой том уже существовал. Используйте прежний образ приложения, если он прошёл репетицию на PG19.
- Сохраните текущий Compose, `secrets/runtime.env`, метаданные релиза и конфигурацию nginx в закрытой копии для отката. Проверьте свободное место для старого тома, нового тома и дампов, восстановление из зашифрованной копии и запас времени по результатам репетиции.
- Проверьте штатный бэкап и доступ к его ключу. Установите режим обслуживания на уровне входящего трафика, который действует и во время публикации nginx-конфига релизным playbook. Остановите приложение и другие источники записи, включая ручные административные операции, на всё окно. Приостановите расписания, которые могут запустить бэкап или restore drill посреди переноса, и дождитесь завершения уже запущенных заданий. Старый `postgres` оставьте работающим до начала штатного переключения. Релизный playbook делает зашифрованный pre-release backup через `exec postgres` до перезапуска `lewo.service`.

В чистом окружении для первого релиза внешний том можно создать командой `docker volume create lewo-production-postgres-data-pg19`. При переносе действующей базы том создаётся во время восстановления.

## 2. Снять дампы на остановленных записях

Выполняйте в Bash на сервере с правами на Docker и доступом к `/srv/apps/lewo`. Каталог `/root` здесь служит примером закрытого места для временных файлов. Записывайте дампы только на защищённый диск. Дамп ролей содержит хеши паролей. Любая копия за пределами этого каталога должна быть зашифрована.

```bash
set -euo pipefail
umask 077
lewo_root=/srv/apps/lewo
lewo_work="$(mktemp -d /root/lewo-pg19.XXXXXX)"
lewo_compose=(docker compose --env-file "$lewo_root/secrets/runtime.env"
  --file "$lewo_root/compose.yml")
lewo_target_image=postgres:19.0@sha256:4ea94de574c17f0372722806c949757050fbb1cd7648410fe45d6bba275cc00e
lewo_target_volume=lewo-production-postgres-data-pg19
lewo_restore_container=lewo-pg19-migration
lewo_bootstrap_role=lewo_migrate

lewo_source_id="$("${lewo_compose[@]}" ps -q postgres)"
test -n "$lewo_source_id"
docker inspect --format '{{range .Mounts}}{{if eq .Destination "/var/lib/postgresql"}}{{println .Name}}{{end}}{{end}}' "$lewo_source_id"
"${lewo_compose[@]}" exec -T postgres psql -X -U lewo_migrate -d lewo \
  -v ON_ERROR_STOP=1 -c 'SHOW server_version' -c '\l' -c '\db' -c '\dx'
```

Сверьте исходный том и версию 18.x. Пример ниже переносит пользовательскую базу `lewo`. Если есть другие пользовательские базы, нестандартные tablespaces или расширения, отдельно учтите их в репетиции и порядке восстановления. Убедитесь, что исходный bootstrap-суперпользователь — `lewo_migrate`, как в серверном Compose. Инициализируйте целевой кластер с тем же bootstrap-пользователем. На репетиции с другим пользователем PostgreSQL отклонил восстановление членства в ролях, где в дампе указан `GRANTED BY lewo_migrate`.

```bash
"${lewo_compose[@]}" stop app
"${lewo_compose[@]}" exec -T postgres pg_dumpall -U lewo_migrate \
  --globals-only --quote-all-identifiers > "$lewo_work/globals.sql"
"${lewo_compose[@]}" exec -T postgres pg_dump -U lewo_migrate -d lewo \
  --format=custom --quote-all-identifiers > "$lewo_work/lewo.dump"
test -s "$lewo_work/globals.sql"
test -s "$lewo_work/lewo.dump"
(cd "$lewo_work" && sha256sum globals.sql lewo.dump > SHA256SUMS)
```

Перед снятием дампов проверьте, что остальные писатели тоже остановлены. Сохраните зашифрованную копию обоих файлов и контрольных сумм до переключения. Штатный `lewo-backup.service` отдельно сохраняет дамп базы с `--no-owner`. Для этого перехода нужны также глобальные роли, владельцы объектов и ACL из дампа миграции. [Документация pg_dumpall](https://www.postgresql.org/docs/19/app-pg-dumpall.html)

## 3. Восстановить пустой PostgreSQL 19

Убедитесь, что целевой том и временный контейнер с указанными именами отсутствуют. Для повтора после неудачного восстановления используйте новый пустой том с согласованным именем. Из копии SQL удалите ровно одну команду создания уже существующего bootstrap-пользователя. Сохраните `ALTER ROLE` из дампа, который восстанавливает его атрибуты и хеш пароля. У оригинального дампа и его контрольной суммы остаётся независимая копия. [Примечания к восстановлению pg_dumpall](https://www.postgresql.org/docs/19/app-pg-dumpall.html#APP-PG-DUMPALL-NOTES)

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

Сверьте версию сервера, владельцев схем и таблиц, членство и права ролей, активный каталог, записи account policy и контрольные количества строк с источником. Проверьте, что прикладные LOGIN-роли подключаются со штатными секретами и разделение прав сохранено. Сопоставьте роли из дампа с фиксированным списком в серверном `ansible/roles/lewo_app/files/restore-drill.sh`. Сейчас в списке есть `lewo_account_policy`, а серверный сценарий выдачи LOGIN-ролей использует и `lewo_account_policy_runtime`. Если код drill не создаёт нужных получателей прав, приведите его в соответствие с дампом до переключения. При ошибке оставьте старый кластер источником данных и остановите переключение. [Документация pg_restore](https://www.postgresql.org/docs/19/app-pgrestore.html)

## 4. Переключить и проверить

1. Остановите временный контейнер командой `docker stop "$lewo_restore_container"`. Именованный том останется на месте. Старый сервис `postgres` по-прежнему нужен для pre-release backup.
2. Примените согласованное изменение в `config-cherryserver` через штатный `ansible/playbooks/lewo-release.yml` с `--limit cherryserver_01` и предусмотренными там флагами релиза. Пройдите check mode и apply в порядке из `docs/lewo-production-runbook.md` серверного репозитория. Штатная последовательность запуска — PostgreSQL, миграции приложения, LOGIN-роли, импорт каталога, проверки состояния релиза и приложение. Сохраните режим обслуживания до приёмки.
3. Через новый Compose подтвердите фактическое подключение `postgres` к `lewo-production-postgres-data-pg19`, версию 19.0 и успешное завершение `migrate`, `login-roles`, `catalogue-import` и `release-state`. Проверьте HTTP 200 и ожидаемые ответы на `http://127.0.0.1:18080/live` и `/ready`. Проверьте авторизованное чтение данных и маршрутизацию через nginx, пока запись закрыта.
4. Откройте трафик после приёмки. Убедитесь, что расписания бэкапа и restore drill активны. Проверьте новый зашифрованный бэкап и его восстановление в изолированную базу. Сохраните старый том и артефакты переключения на согласованный срок отката.

## Откат

До открытия записи остановите приложение и новый PostgreSQL, восстановите сохранённые Compose, runtime.env, метаданные и nginx-конфигурацию. Запустите прежний образ PostgreSQL 18.7 с прежним томом, затем прежний релиз приложения. Сверьте том, версию БД и готовность приложения перед снятием режима обслуживания. `lewo-rollback.yml` меняет образ приложения и не переключает том базы.

После записей в PostgreSQL 19 вернуться на старый том можно только по отдельно согласованному плану с учётом изменений, сделанных после переключения. Сохраните оба тома и бэкапы. `docker compose down -v` для этой операции не используется.

## Отдельная база Temporal

PostgreSQL из `config-cherryserver` обслуживает приложение. Серверный Temporal использует собственный Compose и две базы `temporal` и `temporal_visibility`. Если этот стек развёрнут на сервере, переносите его в отдельное окно. Остановите писателей через штатный lifecycle, восстановите обе базы в отдельный том, примените схему Temporal перед запуском Server и проверьте mTLS, namespace и видимость workflow до возобновления работы. [Конфигурация и порядок обновления Temporal](README.md#postgresql-19-migration)
