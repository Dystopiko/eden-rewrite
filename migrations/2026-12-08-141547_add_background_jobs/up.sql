CREATE TYPE background_job_status_enum AS enum (
    'pending',
    'failed'
);

CREATE TABLE background_jobs (
    id uuid PRIMARY KEY NOT NULL,
    queue varchar(64) NOT NULL,
    job_type varchar(64) NOT NULL,
    payload jsonb NOT NULL,
    operation_id varchar(255),

    status background_job_status_enum NOT NULL DEFAULT 'pending',
    priority int2 NOT NULL DEFAULT 0,
    attempts int4 NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    run_at timestamptz NOT NULL DEFAULT now(),
    locked_until timestamptz,
    last_error text,

    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz,

    -- NULL operation IDs are distinct, so jobs without one never conflict.
    UNIQUE (queue, job_type, operation_id)
);

CREATE INDEX background_jobs_claim_idx
    ON background_jobs (priority DESC, run_at)
    WHERE status = 'pending';
