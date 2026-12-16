use fluxpay_core::domain::payment::PaymentMethod;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmCheckout {
    pub method: PaymentMethod,
}
