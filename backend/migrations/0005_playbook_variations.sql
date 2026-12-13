CREATE TABLE playbook_variations (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL,
    playbook_id uuid NOT NULL,
    name text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 100),
    position integer NOT NULL DEFAULT 0,
    archived_at timestamptz,
    entry_rules jsonb NOT NULL DEFAULT '[]',
    exit_rules jsonb NOT NULL DEFAULT '[]',
    UNIQUE(user_id, playbook_id, id),
    FOREIGN KEY(user_id, playbook_id) REFERENCES playbooks(user_id, id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX active_variation_name
    ON playbook_variations(playbook_id, lower(btrim(name))) WHERE archived_at IS NULL;
CREATE TABLE playbook_variation_labels (
    user_id uuid NOT NULL,
    playbook_id uuid NOT NULL,
    variation_id uuid NOT NULL,
    label_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('edge', 'entry_tactic')),
    PRIMARY KEY(variation_id, label_id),
    FOREIGN KEY(user_id, playbook_id, variation_id)
        REFERENCES playbook_variations(user_id, playbook_id, id) ON DELETE CASCADE,
    FOREIGN KEY(user_id, label_id, kind)
        REFERENCES journal_labels(user_id, id, kind) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX variation_labels_by_label ON playbook_variation_labels(label_id);
ALTER TABLE trade_annotations
    ADD COLUMN playbook_variation_id uuid,
    ADD COLUMN playbook_added_labels jsonb,
    ADD FOREIGN KEY(user_id, playbook_id, playbook_variation_id)
        REFERENCES playbook_variations(user_id, playbook_id, id) DEFERRABLE INITIALLY DEFERRED,
    ADD CHECK (playbook_variation_id IS NULL OR playbook_id IS NOT NULL),
    ADD CHECK (playbook_added_labels IS NULL OR (
        playbook_id IS NOT NULL
        AND jsonb_typeof(playbook_added_labels->'edges') = 'array'
        AND jsonb_typeof(playbook_added_labels->'entry_tactics') = 'array'
    ) IS TRUE);
CREATE INDEX reviewed_by_variation ON trade_annotations(workspace_id, playbook_id, playbook_variation_id)
    WHERE playbook_id IS NOT NULL AND orphaned_at IS NULL;

-- Older binaries may read flat effective rules, but cannot create an incomplete variation review.
CREATE FUNCTION guard_playbook_variation_assignment() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.playbook_id IS NOT DISTINCT FROM OLD.playbook_id
        AND NEW.playbook_snapshot IS NOT DISTINCT FROM OLD.playbook_snapshot
        AND NEW.playbook_variation_id IS NOT DISTINCT FROM OLD.playbook_variation_id THEN
        RETURN NEW;
    END IF;
    IF NEW.playbook_id IS NOT NULL AND (
        NEW.playbook_variation_id IS NOT NULL OR EXISTS(
            SELECT 1 FROM playbook_variations WHERE playbook_id=NEW.playbook_id AND user_id=NEW.user_id
        )
    ) AND (
        NEW.playbook_variation_id IS NULL
        OR NEW.playbook_snapshot->>'format_version' IS DISTINCT FROM '2'
        OR NEW.playbook_snapshot#>>'{variation,id}' IS DISTINCT FROM NEW.playbook_variation_id::text
    ) THEN
        RAISE EXCEPTION 'A variation selection and complete saved copy are required' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER require_complete_variation_assignment BEFORE INSERT OR UPDATE ON trade_annotations
    FOR EACH ROW EXECUTE FUNCTION guard_playbook_variation_assignment();

CREATE FUNCTION guard_playbook_base_labels() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS(SELECT 1 FROM playbook_variations WHERE playbook_id=NEW.playbook_id)
        AND EXISTS(SELECT 1 FROM playbook_labels WHERE playbook_id=NEW.playbook_id) THEN
        RAISE EXCEPTION 'Variation playbooks cannot also have base labels' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER variation_base_labels AFTER INSERT OR UPDATE ON playbook_labels
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION guard_playbook_base_labels();
CREATE CONSTRAINT TRIGGER variation_has_no_base_labels AFTER INSERT OR UPDATE ON playbook_variations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION guard_playbook_base_labels();
