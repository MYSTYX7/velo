-- The sticker behind each sticker reaction, by the id of the message it came
-- in. The reaction itself is a row of `reactions` whose emoji names that id.
-- A row outlives its reaction: WhatsApp takes a sticker reaction back by
-- deleting this message, and that must not be read as a deleted message.
CREATE TABLE reaction_stickers (
    device_id INTEGER NOT NULL REFERENCES device(id) ON DELETE CASCADE,
    chat_jid TEXT NOT NULL,
    sticker_id TEXT NOT NULL,
    target_id TEXT NOT NULL,
    proto BLOB NOT NULL,
    PRIMARY KEY (device_id, chat_jid, sticker_id)
) WITHOUT ROWID;
