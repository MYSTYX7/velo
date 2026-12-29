-- Replies written under a community announcement. WhatsApp keeps them out of
-- the conversation and shows them from the announcement they answer, so they
-- are not rows of `messages`. A deleted one stays without its content: an
-- older copy from the phone's history must not bring it back.
CREATE TABLE thread_replies (
    device_id INTEGER NOT NULL REFERENCES device(id) ON DELETE CASCADE,
    chat_jid TEXT NOT NULL,
    msg_id TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    sender_jid TEXT NOT NULL,
    from_me BOOLEAN NOT NULL,
    timestamp_ms BIGINT NOT NULL,
    kind TEXT NOT NULL,
    text_content TEXT,
    proto BLOB,
    edited_at_ms BIGINT,
    revoked BOOLEAN NOT NULL DEFAULT FALSE,
    PRIMARY KEY (device_id, chat_jid, msg_id)
) WITHOUT ROWID;

CREATE INDEX idx_thread_replies_parent
    ON thread_replies (device_id, chat_jid, parent_id, timestamp_ms);
