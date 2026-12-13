CREATE TABLE playbook_edges (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL,
    playbook_id uuid NOT NULL,
    label_id uuid NOT NULL,
    kind text NOT NULL DEFAULT 'edge' CHECK (kind = 'edge'),
    position integer NOT NULL,
    archived_at timestamptz,
    entry_rules jsonb NOT NULL DEFAULT '[]',
    exit_rules jsonb NOT NULL DEFAULT '[]',
    UNIQUE(user_id, playbook_id, id),
    FOREIGN KEY(user_id, playbook_id) REFERENCES playbooks(user_id, id) ON DELETE CASCADE,
    FOREIGN KEY(user_id, label_id, kind) REFERENCES journal_labels(user_id, id, kind)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX playbook_edges_by_label ON playbook_edges(label_id);

CREATE TABLE playbook_tactics (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL,
    playbook_id uuid NOT NULL,
    edge_id uuid NOT NULL,
    label_id uuid NOT NULL,
    kind text NOT NULL DEFAULT 'entry_tactic' CHECK (kind = 'entry_tactic'),
    position integer NOT NULL,
    archived_at timestamptz,
    entry_rules jsonb NOT NULL DEFAULT '[]',
    exit_rules jsonb NOT NULL DEFAULT '[]',
    FOREIGN KEY(user_id, playbook_id, edge_id) REFERENCES playbook_edges(user_id, playbook_id, id)
        ON DELETE CASCADE,
    FOREIGN KEY(user_id, label_id, kind) REFERENCES journal_labels(user_id, id, kind)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX playbook_tactics_by_label ON playbook_tactics(label_id);
ALTER TABLE trade_annotations ADD COLUMN playbook_selection jsonb NOT NULL DEFAULT '[]'
    CHECK (jsonb_typeof(playbook_selection) = 'array');
CREATE INDEX reviewed_by_playbook_selection ON trade_annotations
    USING gin(playbook_selection jsonb_path_ops)
    WHERE playbook_id IS NOT NULL AND orphaned_at IS NULL;

DROP TRIGGER require_complete_variation_assignment ON trade_annotations;

CREATE FUNCTION guard_playbook_hierarchy_assignment() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.playbook_id IS NOT DISTINCT FROM OLD.playbook_id
        AND NEW.playbook_snapshot IS NOT DISTINCT FROM OLD.playbook_snapshot
        AND NEW.playbook_selection IS NOT DISTINCT FROM OLD.playbook_selection THEN
        RETURN NEW;
    END IF;
    IF NEW.playbook_id IS NOT NULL AND EXISTS (
        SELECT 1 FROM playbook_edges WHERE playbook_id=NEW.playbook_id AND user_id=NEW.user_id
    ) AND (
        NEW.playbook_snapshot->>'format_version' IS DISTINCT FROM '3'
        OR NEW.playbook_snapshot->'selections' IS DISTINCT FROM NEW.playbook_selection
        OR jsonb_array_length(NEW.playbook_selection) = 0
    ) THEN
        RAISE EXCEPTION 'Choose edges and tactics and save their complete checklist' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER require_complete_playbook_hierarchy BEFORE INSERT OR UPDATE ON trade_annotations
    FOR EACH ROW EXECUTE FUNCTION guard_playbook_hierarchy_assignment();

CREATE FUNCTION guard_playbook_hierarchy_labels() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS(SELECT 1 FROM playbook_edges WHERE playbook_id=NEW.playbook_id)
        AND EXISTS(SELECT 1 FROM playbook_labels WHERE playbook_id=NEW.playbook_id) THEN
        RAISE EXCEPTION 'Choose labels within edge and tactic cards' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER hierarchy_has_no_base_labels AFTER INSERT OR UPDATE ON playbook_edges
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION guard_playbook_hierarchy_labels();
CREATE CONSTRAINT TRIGGER base_labels_have_no_hierarchy AFTER INSERT OR UPDATE ON playbook_labels
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION guard_playbook_hierarchy_labels();
