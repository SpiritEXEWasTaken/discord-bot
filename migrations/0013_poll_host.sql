-- Who started the poll (NULL for polls made before this column existed).
ALTER TABLE polls ADD COLUMN host_id INTEGER;
