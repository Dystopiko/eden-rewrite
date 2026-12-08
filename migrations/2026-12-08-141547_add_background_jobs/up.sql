CREATE TYPE background_job_status_enum AS enum (
    'completed',
    'pending',
    'failed'
);

CREATE TABLE background_jobs (
    id uuid PRIMARY KEY NOT NULL,
    queue varchar(64) NOT NULL,
    job_type varchar(64) NOT NULL,
    payload jsonb NOT NULL,

    -- Names the logical operation a job belongs to, such as the ID of the record the job acts on
    -- ("challenge-42") or an HTTP Idempotency-Key. It keeps a retried request from enqueueing
    -- its job twice. See the UNIQUE constraint below for how it is enforced.
    --
    -- Leave it NULL when running the job twice is harmless. The caller picks the value, and it
    -- must be the same on every retry of the same operation.
    operation_id varchar(255),

    status background_job_status_enum NOT NULL DEFAULT 'pending',
    priority int2 NOT NULL DEFAULT 0,
    attempts int4 NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    run_at timestamptz NOT NULL DEFAULT now(),
    last_error text,

    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz,

    -- Allows one job per (queue, job_type, operation_id)
    UNIQUE (queue, job_type, operation_id)
);

CREATE INDEX background_jobs_claim_idx
    ON background_jobs (priority DESC, run_at)
    WHERE status = 'pending';
