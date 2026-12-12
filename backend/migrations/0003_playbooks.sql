CREATE TABLE playbooks (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 100),
    entry_rules jsonb NOT NULL,
    exit_rules jsonb NOT NULL,
    notes jsonb NOT NULL,
    record_version integer NOT NULL DEFAULT 1 CHECK (record_version > 0),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(user_id, id)
);

CREATE UNIQUE INDEX active_playbook_name ON playbooks(user_id, lower(btrim(name))) WHERE archived_at IS NULL;
ALTER TABLE journal_labels ADD UNIQUE(user_id, id, kind);

-- Account deletion cascades through workspaces to annotations, and directly to labels.
-- Check references after both paths finish, while still rejecting a standalone label delete.
ALTER TABLE trade_annotation_labels
    ALTER CONSTRAINT trade_annotation_labels_label_id_kind_fkey DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE playbook_labels (
    user_id uuid NOT NULL,
    playbook_id uuid NOT NULL,
    label_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('edge', 'entry_tactic')),
    PRIMARY KEY(playbook_id, label_id),
    FOREIGN KEY(user_id, playbook_id) REFERENCES playbooks(user_id, id) ON DELETE CASCADE,
    FOREIGN KEY(user_id, label_id, kind) REFERENCES journal_labels(user_id, id, kind) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX playbook_labels_by_label ON playbook_labels(label_id);

ALTER TABLE trade_annotations
    ADD COLUMN playbook_id uuid,
    ADD COLUMN playbook_snapshot jsonb,
    ADD COLUMN playbook_answers jsonb,
    ADD FOREIGN KEY(user_id, playbook_id) REFERENCES playbooks(user_id, id) DEFERRABLE INITIALLY DEFERRED,
    ADD CHECK (num_nonnulls(playbook_id, playbook_snapshot, playbook_answers) IN (0, 3));
CREATE INDEX reviewed_by_playbook ON trade_annotations(workspace_id, playbook_id)
    WHERE playbook_id IS NOT NULL AND orphaned_at IS NULL;

-- Template label changes always update their parent in the same transaction.
CREATE TRIGGER playbooks_notify_insert AFTER INSERT ON playbooks REFERENCING NEW TABLE AS changed
    FOR EACH STATEMENT EXECUTE FUNCTION notify_user_change('labels');
CREATE TRIGGER playbooks_notify_update AFTER UPDATE ON playbooks REFERENCING NEW TABLE AS changed
    FOR EACH STATEMENT EXECUTE FUNCTION notify_user_change('labels');
CREATE TRIGGER playbooks_notify_delete AFTER DELETE ON playbooks REFERENCING OLD TABLE AS changed
    FOR EACH STATEMENT EXECUTE FUNCTION notify_user_change('labels');
