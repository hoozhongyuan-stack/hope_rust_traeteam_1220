-- B5 S0 跨批最小基座：sys_connection / sys_attachment / sys_event / sys_consume（TBD-100/104/106）

-- 15.13 sys_connection
CREATE TABLE sys_connection (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    code varchar(64) NOT NULL,
    environment varchar(24) NOT NULL,
    provider varchar(64) NOT NULL,
    endpoint varchar(512) NOT NULL,
    credential_ref varchar(180) NOT NULL,
    scopes jsonb NOT NULL,
    active boolean NOT NULL DEFAULT false,
    expires_at timestamptz(6),
    last_check_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_sys_connection_01 ON sys_connection (environment, code);
CREATE INDEX ix_sys_connection_02 ON sys_connection (active, expires_at);

-- 15.18 sys_attachment
CREATE TABLE sys_attachment (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    file_id uuid NOT NULL,
    object_type varchar(48) NOT NULL,
    object_id uuid NOT NULL,
    usage varchar(48) NOT NULL,
    visibility varchar(24) NOT NULL,
    detached_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_sys_attachment_01 ON sys_attachment (object_type, object_id, file_id, usage);
CREATE INDEX ix_sys_attachment_02 ON sys_attachment (file_id);
ALTER TABLE sys_attachment ADD CONSTRAINT fk_sys_attachment_file_id FOREIGN KEY (file_id) REFERENCES sys_file(id);

-- 15.21 sys_event
CREATE TABLE sys_event (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    event_key varchar(128) NOT NULL,
    event_code varchar(64) NOT NULL,
    object_type varchar(48) NOT NULL,
    object_id uuid NOT NULL,
    source_revision bigint NOT NULL,
    occurred_at timestamptz(6) NOT NULL,
    recorded_at timestamptz(6) NOT NULL,
    request_id varchar(96) NOT NULL,
    snapshot jsonb NOT NULL,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX uq_sys_event_01 ON sys_event (event_key);
CREATE INDEX ix_sys_event_02 ON sys_event (object_type, object_id, source_revision);
CREATE INDEX ix_sys_event_03 ON sys_event (event_code, occurred_at);

-- 15.22 sys_consume
CREATE TABLE sys_consume (
    id uuid NOT NULL DEFAULT uuidv7() PRIMARY KEY,
    event_id uuid NOT NULL,
    consumer varchar(64) NOT NULL,
    result varchar(24) NOT NULL DEFAULT 'pending',
    target_id uuid,
    completed_at timestamptz(6),
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_sys_consume_result CHECK (result IN ('pending','done','unknown','failed'))
);
CREATE UNIQUE INDEX uq_sys_consume_01 ON sys_consume (consumer, event_id);
CREATE INDEX ix_sys_consume_02 ON sys_consume (result, created_at);
CREATE INDEX ix_sys_consume_03 ON sys_consume (event_id);
ALTER TABLE sys_consume ADD CONSTRAINT fk_sys_consume_event_id FOREIGN KEY (event_id) REFERENCES sys_event(id);

ALTER TABLE sys_consume ADD COLUMN locked_by varchar(64);
ALTER TABLE sys_consume ADD COLUMN locked_until timestamptz(6);
ALTER TABLE sys_consume ADD COLUMN attempts integer NOT NULL DEFAULT 0;
ALTER TABLE sys_consume ADD COLUMN next_retry_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP;
ALTER TABLE sys_consume ADD COLUMN last_error text;
CREATE INDEX ix_sys_consume_04 ON sys_consume (next_retry_at, locked_until) WHERE result IN ('pending','failed');
