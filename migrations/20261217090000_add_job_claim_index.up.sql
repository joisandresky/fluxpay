-- Hot-path queue claim index without the leading kind column.
CREATE INDEX jobs_claim_ready_idx
    ON jobs (available_at, id) WHERE state IN ('READY', 'RETRY_WAIT');
