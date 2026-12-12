-- Receipts outlive an HTTP response, but never contain note text, answers or bearer tokens.
CREATE TABLE mcp_operations (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    client_id text NOT NULL,
    operation_id uuid NOT NULL,
    command_hash text NOT NULL,
    receipt jsonb,
    preview_hash text,
    token_hash text,
    confirm_until timestamptz,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '30 days',
    PRIMARY KEY (user_id, client_id, operation_id),
    CHECK ((receipt IS NULL AND preview_hash IS NOT NULL AND token_hash IS NOT NULL AND confirm_until IS NOT NULL)
        OR (receipt IS NOT NULL AND preview_hash IS NULL AND token_hash IS NULL AND confirm_until IS NULL))
);
CREATE INDEX mcp_operations_expiry ON mcp_operations(expires_at);
