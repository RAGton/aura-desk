-- V020__chat_reasoning_content.sql
-- Preserves the model's reasoning block alongside the answer.
--
-- MiniMax M3.1 / M3 return the thinking separately from the answer on the
-- OpenAI-compatible endpoint (`reasoning_content`), and the vendor requires
-- the complete assistant message -- including that field -- to be sent back
-- on the next request so the chain of thought and the prompt cache stay
-- valid. The chat history kept only the answer, so the reasoning was dropped
-- on every turn and the cache prefix was invalidated.
--
-- The column is nullable: rows written before this migration have no
-- reasoning, and that is a valid state.

ALTER TABLE chat_messages ADD COLUMN reasoning_content TEXT;
