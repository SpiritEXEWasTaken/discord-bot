-- Phase 6 follow-up: an optional reason given when a ticket is closed.
ALTER TABLE tickets ADD COLUMN close_reason TEXT;
