-- When a chat was last archived or taken out of the archive, so that an older
-- decision arriving late cannot undo a newer one. Zero is a chat whose answer
-- has no known time.
ALTER TABLE chats ADD COLUMN archive_decided_ms BIGINT NOT NULL DEFAULT 0;

-- The phone's "Keep chats archived" setting. `unarchive_chats` is true when it
-- is off: a new message then takes its chat out of the archive, and the phone
-- sends no update for the chat itself. No row means the setting is not known.
CREATE TABLE archive_settings (
    device_id INTEGER PRIMARY KEY NOT NULL REFERENCES device(id) ON DELETE CASCADE,
    unarchive_chats BOOLEAN NOT NULL,
    decided_at_ms BIGINT NOT NULL
);

-- Accounts whose archive was read from the server again after Velo learned to
-- keep the two above. The server does not send them a second time by itself,
-- so an account paired before this migration has to ask once.
CREATE TABLE archive_replayed (
    device_id INTEGER PRIMARY KEY NOT NULL REFERENCES device(id) ON DELETE CASCADE
);
