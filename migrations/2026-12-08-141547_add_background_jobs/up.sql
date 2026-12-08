CREATE TYPE background_job_status_enum AS enum (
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
    locked_until timestamptz,
    last_error text,

    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz,

    -- Allows one job per (queue, job_type, operation_id). The insert query uses
    -- ON CONFLICT DO NOTHING on these columns, so enqueueing an operation that already has a job
    -- inserts nothing and reports that to the caller. Because the database enforces it, two
    -- concurrent retries cannot both insert it.
    --
    -- Things to know when relying on it:
    --   * NULL operation IDs are distinct from each other, so jobs without one never conflict.
    --   * The ID is scoped to the queue and job type. The same ID on another job type is
    --     a different operation.
    --   * It only deduplicates while the row exists. A job is deleted when it succeeds, which
    --     frees its ID for reuse. A job with status 'failed' stays in the table and keeps its ID
    --     reserved until someone deletes it.
    --   * The payload is not compared. A retry that sends different data under the same ID is
    --     dropped, and the stored job keeps the data from the first insert.
    --   * It prevents duplicate enqueues, not duplicate runs. Delivery is at least once, so a job
    --     can still run twice if a worker loses its lease before recording success.
    UNIQUE (queue, job_type, operation_id)
);

CREATE INDEX background_jobs_claim_idx
    ON background_jobs (priority DESC, run_at)
    WHERE status = 'pending';
