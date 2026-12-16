CREATE TABLE rate_limit_windows (
    bucket_key TEXT NOT NULL,
    window_start TIMESTAMPTZ NOT NULL,
    count INTEGER NOT NULL CHECK (count > 0),
    PRIMARY KEY (bucket_key, window_start)
);

CREATE INDEX rate_limit_windows_cleanup_idx ON rate_limit_windows (window_start);
