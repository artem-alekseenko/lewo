# LEWO deployment runbooks

The server configuration of `lewo.app` is in `config-cherryserver`. This
directory holds the runbooks that the owner follows with it:

- [Release of a production image](production-image-release.md)
- [Import of the dictionary](knowledge-import-runbook.md)
- [Recreation of the databases](database-recreation-runbook.md)
- [Upgrade to PostgreSQL 19](postgresql-19-server-upgrade.md)
- [Closed preview](closed-preview-runbook.md)

The development orchestrator runs only on the owner's computer and has no server
deployment.
