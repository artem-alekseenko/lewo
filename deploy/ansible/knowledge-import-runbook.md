# Импорт словаря, частотных данных и включение vocabulary

Документ описывает, как оператор загружает закреплённый снимок английского Wiktionary (Wiktextract), активирует его и включает флаг `LEWO_VOCABULARY_ENABLED`. Приложение само снимок не скачивает, миграции его не загружают. [Требования](../../specs/018-vocabulary-core/spec.md#migration-requirements-mandatory) · [ADR об импорте](../../specs/018-vocabulary-core/adrs/0001-dictionary-snapshot-import.md)

Тот же бинарник загружает частотные данные Wordfreq и WordNet, строит очередь английских слов и отчёт о полноте словаря (раздел 6). [Требования 020](../../specs/020-lexical-frequency/spec.md) · [ADR о частотных данных](../../specs/020-lexical-frequency/adrs/0001-frequency-data.md)

## Одобрение владельца

**Каждый шаг на проде (`lewo.app`) требует отдельного явного одобрения владельца.** Подготовка окружения, импорт, активация, загрузка частотных источников, `rank` и включение флага одобряются по отдельности. `queue` и `coverage` данные не меняют, но на проде их тоже запускают только с одобрения. Одобрение выпуска образа их не разрешает, и успешный шаг не разрешает следующий. Запишите, кто и когда одобрил шаг, вместе с меткой версии и digest.

Сначала пройдите всю процедуру на изолированном стенде с тем же файлом. На прод идёт только файл, digest которого проверен на стенде.

## 1. Подготовить окружение

- Выпущен образ с `/app/knowledge_import`, миграции применены. Флаг выключен.
- В Compose окружения есть сервис `knowledge-import` и переменные из [deploy/compose.yaml](../compose.yaml). Compose прода хранится в `config-cherryserver`, Compose стенда — в `deploy/isolated-test/compose.yaml`. На стенде сервис уже есть, а переменные лежат в `/srv/apps/lewo-isolated-test/secrets/vocabulary.env` (строки `ИМЯ=значение`, режим 0600). Их читает `compose-step.sh`. На прод сервис и переменные добавляются отдельным изменением.
- На диске есть место для файла (около 2,9 ГБ) и для строк в PostgreSQL (оценка — до 3 ГиБ на версию). При обновлении старая и новая версии хранятся одновременно. Распаковывать файл не нужно. Частотным файлам нужно около 12 МБ.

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

### Первый импорт по правилу 2

Образ 020 строит ключ поиска без знаков ударения (`lexeme-normalization/2`). Он также принимает сербскую латиницу и экавские формы, а латиницу без кириллической пары выводит сам (`wiktextract-mapping/2`). Миграции старые строки не переписывают. Пока активна версия, импортированная прошлым образом, слова с ударением ищутся как раньше, то есть `собака` не находит `соба́ка`.

Первый импорт новым образом делайте **тем же закреплённым файлом**, что активен сейчас: дамп 2026-10-01, SHA-256 `5ff2c072f8099f2d2ce484bd6957bf179f046d2ad37bc36555edf8bb84cb5291`. Тогда изменятся только правила. Возьмите файл из сохранённого каталога, проверьте его `sha256sum -c SHA256SUMS` и не скачивайте заново. Метка должна быть новой, например `lewo_label=enwiktionary-2026-10-01-r2`. Затем пройдите шаги 4 и 5 и выполните `rank` (раздел 6.3).

### Импорт по правилу 3

Образ 021 применяет правило `wiktextract-mapping/3`. Экавскую пару он ищет по всем строкам файла, а не в одной строке, потому что одно значение может занимать несколько строк. Метки `Ekavian`, `Serbia` и `Serbian` он сохраняет в сербских формах, и отчёт `coverage` больше не считает такие формы непроверенными. Ключи понятий не меняются. Версия, импортированная прошлым образом, остаётся на прежнем правиле. Чтобы перейти на правило 3, импортируйте тот же закреплённый файл с новой меткой, например `lewo_label=enwiktionary-2026-10-01-r3`, пройдите шаги 4 и 5 и выполните `rank`. Значения, все формы которых теперь отброшены, активация снимает и считает.

## 4. Проверить отчёт

Команда выводит строку аудита JSON, затем отчёт. Сохраните весь вывод. Формат отчёта:

```text
imported enwiktionary-2026-10-01 (<n> lines, <n> batches, sha256 <digest>)
  en: <n> entry senses, 0 translations
  ru: 0 entry senses, <n> translations
  dropped unmapped_code: <n>
  dropped sr_out_of_scope_label: <n>
  dropped sr_ekavian_pair: <n>
  derived sr_derived_latin: <n>
```

Строки `dropped` выводятся в порядке счётчиков, здесь показаны не все. Образ 020 добавляет три счётчика сербских форм:

| Строка | Что считает | На закреплённом файле (research R3) |
| --- | --- | --- |
| `dropped sr_out_of_scope_label` | формы с диалектной меткой (`Ijekavian`, `Ikavian`, `Kajkavian`, `Chakavian`) или с меткой региона без сербской | около 816 |
| `dropped sr_ekavian_pair` | формы, у которых для того же значения есть экавская пара (`mlijeko` при `mleko`) | около 2 025 |
| `derived sr_derived_latin` | латинские формы, выведенные по `sr-cyrl-latn/1` там, где у значения есть только кириллица | значений без латиницы — 531 |

Активируйте версию, только если выполнено всё:

- Команда завершилась с кодом 0, метка и digest совпадают с закреплёнными.
- У `en` ненулевое число `entry senses`.
- Ненулевое число `translations` есть у каждого из тегов `ar`, `fr`, `he`, `it`, `pt-BR`, `pt-PT`, `ru`, `sr-Cyrl`, `sr-Latn`, `zh`, `zh-Hans`, `zh-Hant`. Отдельной строки `sr` не бывает.
- Числа по языкам и строки `dropped` близки к импорту того же файла на стенде или к прошлой версии. Большое `unmapped_code` ожидаемо: так считаются переводы на языки вне каталога. Резкий рост `unmapped_variant`, `invalid_gloss` или `invalid_form` означает, что формат источника мог измениться.
- Счётчики `sr_out_of_scope_label`, `sr_ekavian_pair` и `sr_derived_latin` близки к таблице выше или к импорту того же файла на стенде. При первом импорте по правилу 2 переводов `sr-Latn` заметно больше, чем у версии, импортированной прошлым образом из того же файла.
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

Перед сверкой активация сама обновляет статистику PostgreSQL обеих таблиц L0 (`ANALYZE knowledge.l0_entry_senses, knowledge.l0_translations`). Поэтому её можно запускать сразу после импорта, ручной `ANALYZE` и ожидание autovacuum не нужны. Без свежей статистики сверка на закреплённом файле шла почти 20 минут. Для `ANALYZE` роли импорта нужно право `MAINTAIN` на обе таблицы из миграции 6010. Образ 022 проверяет это право до `ANALYZE` и сверки. Если права нет, активация завершается с кодом 1 и ошибкой `knowledge import failed: role lacks MAINTAIN on the L0 sense or translation table; apply migration 6010`. Ничего не меняется, версия остаётся `imported`. Примените миграции и повторите команду. На проде применение миграций идёт через выпуск образа и требует отдельного одобрения владельца.

Проверьте состояние от имени `lewo_migrate`:

```sql
SELECT version_label, status, encode(file_digest, 'hex') AS sha256,
       imported_at, activated_at, delete_after
  FROM knowledge.source_versions ORDER BY imported_at;
```

Новая версия должна быть `active`, и активная версия должна быть одна. Этот же запрос нужен, если импорт или активация сообщили `audit record failed`: данные уже зафиксированы, повторять команду не нужно. Запишите в журнал метку, digest и времена из таблицы.

Активация новым образом записывает ключ поиска каждому сохранённому слову. После неё этот запрос от имени `lewo_migrate` должен вернуть `0`:

```sql
SELECT count(*) FROM knowledge.lexemes WHERE search_key IS NULL;
```

**После каждой активации выполните `rank` (раздел 6.3).** Очередь и ранги значений привязаны к активной версии. После активации прежнее построение устаревает: поиск показывает значения в прежнем порядке, а `queue` и `coverage` отвечают `dictionary version changed`.

## 6. Частотные данные, очередь и отчёт о полноте

Источники описаны в [ADR 0001 фичи 020](../../specs/020-lexical-frequency/adrs/0001-frequency-data.md), digest закреплены в [research.md](../../specs/020-lexical-frequency/research.md) R4 и R5. Они не дают значений и переводов, а только частоты слов (Wordfreq) и счётчики значений (WordNet). Приложение их не скачивает.

| Источник | Файл | Размер, байт | SHA-256 | Лицензия |
| --- | --- | --- | --- | --- |
| `wordfreq-en` | `wordfreq/data/large_en.msgpack.gz` из пакета Wordfreq 3.1.1 | 1 494 836 | `dffae8066b78dce0a6667cf5f58e567054f902674667090a7ac8a8a44628b05c` | данные CC BY-SA 4.0 |
| `wordnet-3` | `WNdb-3.0.tar.gz` (WordNet 3.0, Princeton) | 10 518 425 | `658b1ba191f5f98c2e9bae3e25c186013158f30ef779f191d2a44e5d25046dc8` | WordNet License |

### 6.1. Скачать и проверить файлы

Wordfreq возьмите со страницы пакета [wordfreq 3.1.1 на PyPI](https://pypi.org/project/wordfreq/3.1.1/#files): колесо `wordfreq-3.1.1-py3-none-any.whl` — это zip-архив, нужный файл лежит внутри. WordNet возьмите со [страницы загрузки WordNet](https://wordnet.princeton.edu/download/current-version) (WordNet 3.0, `WNdb-3.0.tar.gz`). Выполняйте команды в той же сессии Bash, что и шаги 2–5:

```bash
lewo_frequency_dir=/srv/lewo-knowledge/frequency   # новый пустой каталог
mkdir -p "$lewo_frequency_dir"
curl --fail --location --proto '=https' \
  --output "$lewo_frequency_dir/wordfreq-3.1.1-py3-none-any.whl" '<ссылка на wordfreq-3.1.1-py3-none-any.whl>'
unzip -p "$lewo_frequency_dir/wordfreq-3.1.1-py3-none-any.whl" wordfreq/data/large_en.msgpack.gz \
  > "$lewo_frequency_dir/large_en.msgpack.gz"
rm "$lewo_frequency_dir/wordfreq-3.1.1-py3-none-any.whl"
curl --fail --location \
  --output "$lewo_frequency_dir/WNdb-3.0.tar.gz" '<ссылка на WNdb-3.0.tar.gz>'
cat > "$lewo_frequency_dir/SHA256SUMS" <<'EOF'
dffae8066b78dce0a6667cf5f58e567054f902674667090a7ac8a8a44628b05c  large_en.msgpack.gz
658b1ba191f5f98c2e9bae3e25c186013158f30ef779f191d2a44e5d25046dc8  WNdb-3.0.tar.gz
EOF
(cd "$lewo_frequency_dir" && sha256sum -c SHA256SUMS)
gzip --test "$lewo_frequency_dir/large_en.msgpack.gz" "$lewo_frequency_dir/WNdb-3.0.tar.gz"
# Файлы читает контейнер с uid 65532.
chmod 0755 "$lewo_frequency_dir"
chmod 0644 "$lewo_frequency_dir/large_en.msgpack.gz" "$lewo_frequency_dir/WNdb-3.0.tar.gz"
```

`sha256sum -c` должен вывести `OK` для обоих файлов. Если digest не совпал, остановитесь: файл не тот, что закреплён. Не меняйте digest, чтобы загрузка прошла. Новая версия источника — это решение владельца и изменение ADR. Запишите в журнал ссылки, время скачивания и digest. На прод перенесите тот же каталог со стенда и проверьте его `sha256sum -c SHA256SUMS`.

### 6.2. Загрузить источники (`frequency`)

На проде получите одобрение на загрузку.

```bash
lewo_frequency=(docker compose -f deploy/compose.yaml --profile admin run --rm --no-deps
  -v "$lewo_frequency_dir:/frequency:ro" knowledge-import)

"${lewo_frequency[@]}" frequency --source wordfreq-en \
  --file /frequency/large_en.msgpack.gz \
  --sha256 dffae8066b78dce0a6667cf5f58e567054f902674667090a7ac8a8a44628b05c \
  --version-label wordfreq-3.1.1 | tee frequency-wordfreq-en.log

"${lewo_frequency[@]}" frequency --source wordnet-3 \
  --file /frequency/WNdb-3.0.tar.gz \
  --sha256 658b1ba191f5f98c2e9bae3e25c186013158f30ef779f191d2a44e5d25046dc8 \
  --version-label wordnet-3.0 | tee frequency-wordnet-3.log
```

На сервере замените `docker compose -f deploy/compose.yaml` так же, как в шаге 3. Каждая команда выводит строку аудита JSON и одну из строк:

```text
loaded wordfreq-en wordfreq-3.1.1 (<n> records, <n> skipped, <n> rows, <n> builds deleted, sha256 <digest>)
unchanged wordfreq-en
```

- Загрузка идёт одной транзакцией. При несовпадении digest или повреждённой записи команда завершается с ненулевым кодом, прежние данные источника не меняются.
- `unchanged` — этот файл уже загружен, ничего не изменилось. Построение остаётся действующим.
- `loaded` с новым файлом заменяет данные источника и в той же транзакции удаляет все построения (`builds deleted`). После этого снова выполните `rank`.
- Для `wordfreq-en` число `rows` близко к 321 180 формам (research R4). `skipped` — записи, у которых нет допустимого ключа; их должно быть мало. Сравните числа со стендом.
- Каждая загрузка занимает не более 10 минут.

### 6.3. Построить очередь и ранги значений (`rank`)

На проде получите одобрение на построение. Выполняйте `rank` после каждой активации словаря и после каждой загрузки `frequency`, которая вывела `loaded`.

```bash
"${lewo_import[@]}" rank | tee "rank-$lewo_label.log"
```

Ожидаемый вывод: `ranked <n> positioned units, <n> folded, <n> builds of other versions deleted in <n> ms`.

- `rank` строит очередь и ранги значений для активной версии словаря одной транзакцией. Прерванное построение не меняет прежнее, его можно запустить ещё раз.
- Образ 022 перед записью очищает таблицу очереди командой `TRUNCATE`, поэтому её размер не растёт от построения к построению. Для этого роли импорта нужно право `TRUNCATE` на `knowledge.queue_units` из миграции 6011. Без неё `rank` завершается с кодом 1 и ошибкой `knowledge import failed: database unavailable`, прежнее построение не меняется. Примените миграции и повторите команду. На проде применение миграций идёт через выпуск образа и требует отдельного одобрения владельца.
- Код 2 и `source not loaded: wordfreq-en` или `wordnet-3` — источник не загружен, выполните раздел 6.2.
- Пока идёт `rank`, команды `queue` и `coverage` ждут его завершения: `TRUNCATE` блокирует таблицу очереди до конца транзакции. Если `queue` или `coverage` уже идут, `rank` ждёт их. Поиск слов это не затрагивает, он не читает таблицу очереди.
- `frequency` и `rank` не идут одновременно: вторая команда ждёт первую. Активация их не ждёт. Если словарь активировали во время `rank`, построение получится для старой версии и сразу устареет. Выполните `rank` ещё раз.
- Построение занимает не более 10 минут.

### 6.4. Проверить очередь (`queue`)

```bash
"${lewo_import[@]}" queue --limit 20
```

Вывод — строки TSV: позиция, ключ, форма для показа, Zipf леммы, Zipf формы. Неизвестное значение выводится как `unknown`. Слова без частоты стоят в конце. В очереди есть и слова, которых нет в словаре или которые не переведены. Сначала должны идти самые частые английские слова. Если в это время идёт `rank`, `queue` и `coverage` ждут его завершения (раздел 6.3).

Если действующего построения нет, команда завершается с кодом 2 и называет причину. Во всех случаях выполните `rank`:

| Причина | Что произошло |
| --- | --- |
| `no build` | `rank` ещё не выполнялся для этой базы или построение удалено загрузкой источника |
| `dictionary version changed` | активирована другая версия словаря |
| `source changed` | загружен новый файл источника |
| `rule changed` | выпущен образ с другой версией правил |

### 6.5. Отчёт о полноте (`coverage`)

```bash
"${lewo_import[@]}" coverage --top 1000,3000,10000 | tee "coverage-$lewo_label.log"
```

Для каждого N команда выводит отчёт по первым N словам очереди. Каждая метрика выводится как `числитель / знаменатель`:

```text
coverage of the first 1000 units
words in the dictionary: <n> / <n>
words with a translated meaning: <n> / <n>
meanings without translation: <n> / <n>
meanings with a translation: <n> / <n>
filled cells: <n> / <n>
fully translated meanings: <n> / <n>
ru: meanings <n> / <n>, words <n> / <n>
…
meanings with a rank: <n> / <n>
cells filled only by derived sr-Latn rows: <n>
not verified Serbian forms: <n>
  <concept>	<язык>	<форма>
…
Completeness of the meanings the dictionary lists. Missing meanings and correctness are not measured.
```

- Считаются только значения, которые есть в словаре. Отсутствующие значения и правильность переводов отчёт не измеряет.
- `cells filled only by derived sr-Latn rows` — ячейки, где латиница только выведена из кириллицы.
- `not verified Serbian forms` — формы с `je`, которые не подтверждены ни меткой, ни парой. Это обычно правильные слова вроде `polje`. Их проверяет следующая фича, вручную их не правят.
- Порогов у отчёта нет. Сохраните вывод и запишите в журнал основные числа для 1000 и 3000 слов. Без действующего построения команда завершается с кодом 2, как `queue`.

## 7. Включить флаг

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
- **Вернуть прошлый образ:** новые схемы останутся неиспользованными и не мешают ему. Запускайте его без `migrate`, как описано в разделе «Запуск прошлого образа без `migrate`».
- **Вернуть прошлый словарь:** повторно активировать заменённую версию нельзя. Импортируйте её сохранённый файл с новой меткой, например `enwiktionary-2026-09-01-r2`, и пройдите шаги 3–5. С образом 020 затем выполните `rank`. Поэтому храните файл предыдущей версии и его `SHA256SUMS`.

### Запуск прошлого образа без `migrate`

Основание — [research.md](../../specs/021-lexical-frequency-fixes/research.md) R6. `migrate` прошлого образа не принимает базу с миграциями, которых он не знает: `migrate` образа 018 отказывает на 6008–6010, образа 020 — на 6010. Compose запускает `app` только после успешного `migrate`, поэтому обычный запуск прошлого образа останавливается на этом шаге. Схема при этом прошлому образу подходит: миграции 6008–6010 только добавляют столбцы, таблицы и права, и код поиска 018 на такой базе работает. Поэтому прошлый образ запускают без `migrate` и других one-shot, а схему не трогают.

На стенде выполняйте от root на хосте стенда. Скрипт `deploy-image.sh` для отката не подходит: он сначала запускает `migrate`.

```bash
lewo_compose_step=/usr/local/libexec/lewo-test-deploy/compose-step.sh
export LEWO_ISOLATED_IMAGE_DIGEST='<digest прошлого образа без префикса sha256:>'
lewo_previous_image="ghcr.io/artem-alekseenko/lewo-isolated-test-stand@sha256:$LEWO_ISOLATED_IMAGE_DIGEST"
docker image inspect "$lewo_previous_image" > /dev/null ||
  DOCKER_CONFIG=/etc/lewo-test-deploy/docker docker pull --platform linux/amd64 "$lewo_previous_image"
"$lewo_compose_step" up -d --no-deps app
```

Digest прошлого образа записан в логе выкладки (`Previous image …`). Если образа нет на хосте, его скачивают так же, как `deploy-image.sh`. `--no-deps` не даёт Compose запустить `migrate`, `login-roles` и `catalogue-import`. Затем проверьте, что `http://127.0.0.1:18080/live` и `/ready` отвечают `200`. Команды `knowledge-import` этого документа уже запускаются с `--no-deps`, поэтому прошлым образом их выполняют так же, через `"$lewo_compose_step" --profile admin run --rm --no-deps …`.

На проде откат образа требует отдельного одобрения владельца и выполняется через `config-cherryserver`. Процедура выпуска, которая сначала запускает `migrate`, на прошлом образе остановится. Поэтому перед откатом проверьте, что выбранный шаг запускает `app` прошлого образа без `migrate`, как `--no-deps` на стенде. Не запускайте `migrate` прошлого образа и не удаляйте записи миграций, чтобы он прошёл.

Новый образ возвращается обычной выкладкой: его `migrate` знает все миграции.

### Откат образа 020

Основание — [research.md](../../specs/020-lexical-frequency/research.md) R9. Сначала отрепетируйте откат на стенде по [quickstart](../../specs/020-lexical-frequency/quickstart.md#rollback-rehearsal-on-the-test-stand) и запишите commit и digest прошлого образа.

- **Вернуть прошлый образ.** Запускайте его без `migrate` (раздел выше). Миграции 6008 и 6009 только добавляют столбцы и таблицы, обратных миграций нет, ничего не удаляется. Прошлый образ работает на новой схеме: он пишет и читает прежние столбцы, а новые оставляет пустыми. Новый образ считает пустой ключ поиска равным ключу совпадения, поэтому строки обоих образов читаются обоими. Частотные таблицы прошлый образ не читает. Порядок значений по частоте и частотные источники в «О данных» пропадут. Команд `frequency`, `rank`, `queue` и `coverage` в нём нет.
- **Окно происхождения.** Выведенные латинские строки (`sr-cyrl-latn/1`) остаются в L0, и прошлый образ отдаёт их как обычные. Если значение впервые сохранено прошлым образом из такой строки, у его происхождения нет отметки о выводе. Эту отметку добавит следующая активация новым образом (FR-008). Это окно принято. Запишите в журнал время отката и время возврата нового образа.
- **Полностью вернуть поведение 018.** Прошлым образом импортируйте закреплённый файл с новой меткой и активируйте его (шаги 3–5). Активация по прежнему правилу снимет выведенные и вновь принятые сербские формы. Прошлый образ при активации L0 не анализирует, поэтому перед `activate` выполните от имени `lewo_migrate` `ANALYZE knowledge.l0_entry_senses, knowledge.l0_translations;`. Проверьте, что строки L0 и записи пользователей на месте.
- **Снова перейти на образ 020** после полного возврата. Активная версия импортирована прошлым образом, поэтому слова с ударением снова ищутся как раньше. Новым образом импортируйте закреплённый файл с новой меткой и активируйте его (раздел «Первый импорт по правилу 2», шаги 4 и 5), затем выполните `rank`. Частотные источники загружать заново не нужно, если их файлы не менялись.
