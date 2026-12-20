-- Preserve the original source independently of typed SQL projections.
CREATE TABLE source_document (
    name TEXT PRIMARY KEY NOT NULL,
    payload TEXT NOT NULL,
    projection TEXT NOT NULL
);
