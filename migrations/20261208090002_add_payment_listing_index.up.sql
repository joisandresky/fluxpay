CREATE INDEX payment_intents_merchant_created_id_idx
    ON payment_intents (merchant_id, created_at DESC, id DESC);
