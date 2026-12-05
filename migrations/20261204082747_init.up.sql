-- Add up migration script here
CREATE TABLE IF NOT EXISTS users (
  id TEXT PRIMARY KEY,
  email TEXT NOT NULL unique,
  password_hash TEXT NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  updated_at TIMESTAMPTZ,
  deleted_at TIMESTAMPTZ
);

CREATE TABLE IF NOT EXISTS merchants (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  email TEXT NOT NULL unique,
  address TEXT,
  phone_number VARCHAR(50),
  website TEXT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  updated_at TIMESTAMPTZ,
  deleted_at TIMESTAMPTZ
);

CREATE TABLE IF NOT EXISTS merchant_memberships (
  merchant_id TEXT NOT NULL references merchants(id),
  user_id TEXT NOT NULL references users(id),
  role TEXT NOT NULL CHECK (role IN ('owner', 'viewer')),
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (user_id, merchant_id)
);

CREATE UNIQUE INDEX merchant_memberships_one_owner
  ON merchant_memberships (merchant_id)
  WHERE role = 'owner';
