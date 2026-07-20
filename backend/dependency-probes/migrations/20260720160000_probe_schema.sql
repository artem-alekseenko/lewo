CREATE TYPE probe_status AS ENUM ('pending', 'active', 'closed');

CREATE TABLE probe_items (
    id BIGSERIAL PRIMARY KEY,
    label TEXT NOT NULL,
    note TEXT NULL,
    status probe_status NOT NULL DEFAULT 'pending',
    tags TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
