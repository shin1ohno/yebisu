CREATE TABLE orders (
  id text PRIMARY KEY,
  email text NOT NULL,
  lines jsonb NOT NULL,
  coupon text,
  total integer NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);
