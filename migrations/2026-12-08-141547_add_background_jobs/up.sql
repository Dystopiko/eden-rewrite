CREATE TYPE background_job_status_enum AS enum (
    'scheduled',
    'running',
    'completed',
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

    status background_job_status_enum NOT NULL DEFAULT 'scheduled',
    priority int2 NOT NULL DEFAULT 0,
    attempts int4 NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    run_at timestamptz NOT NULL DEFAULT now(),
    last_error text,

    -- Latest time by which a `job_type` must finish. If this time has passed and the Eden
    -- system has not responded to the job properly, the job is considered hung and must be
    -- queued again.
    --
    -- This field replaces `locked_until` as of commit af735af.
    expected_finish_time timestamptz,

    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz,

    -- Allows one job per (queue, job_type, operation_id)
    UNIQUE (queue, job_type, operation_id)
);

CREATE INDEX background_jobs_claim_idx
    ON background_jobs (priority DESC, run_at)
    -- Covers both kinds of job that `claim_next` picks: scheduled jobs that are due, and running
    -- jobs that have passed their `expected_finish_time`.
    WHERE status IN ('scheduled', 'running');
