ALTER TABLE orders ADD COLUMN refunded integer NOT NULL DEFAULT 0;
ALTER TABLE orders ADD COLUMN tax_included boolean NOT NULL DEFAULT false;
