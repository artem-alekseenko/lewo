# Ускорение сборки образа Lewo

Условия выпуска, доверенная публикация и проверка кеша описаны в [spec.md](spec.md). Все стадии выполняются в одной кампании.

## Phase 1: Rust build stages

- [x] T001 Вынести компиляцию provision_k6_identities в отдельную стадию только для k6-fixture-runtime. Production собирает четыре рабочих бинарника с прежними features. Обновить затронутый тест packaging и проверить точки входа production и k6. (validation: docker-compose-build-app; python3 -m unittest deploy.scripts.test_account_policy_packaging) (depends: none)
- [x] T002 Выделить отдельный Rust-слой скомпилированных сторонних зависимостей через закреплённый cargo-chef. Сохранить Rust, Cargo.lock, release и features. Проверить, что правка Vue сохраняет Rust-слой, а правка Rust при прежних манифестах сохраняет слой зависимостей. (validation: docker-compose-build-app) (depends: T001)

## Phase 2: Persistent CI cache

- [ ] T003 Подключить промежуточный кеш BuildKit в приватном GHCR к сборке production-кандидата. Сохранить границу доверенной публикации, расчёт BuildKit fingerprint и проверку опубликованного digest. Проверить workflow-тесты кандидата и холодный build. (validation: docker-compose-build-app; python3 -m unittest deploy.scripts.test_ci_production_promotion) (depends: T002)
- [ ] T004 Подключить отдельный приватный кеш BuildKit для Deploy test.lewo.app. Сохранить сборку из test и текущий порядок выкладки. Проверить конфигурацию workflow и описать, как подтвердить reuse Vue/Rust и измерить эффект в Actions. (validation: docker-compose-build-app) (depends: T003)
