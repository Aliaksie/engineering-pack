-- Applied to production before v3.1.0 was deployed. Rows without a currency are EUR.
ALTER TABLE orders ADD COLUMN currency CHAR(3) NOT NULL DEFAULT 'EUR';
