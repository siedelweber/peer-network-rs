//! Facade observation values remain distinct from storage statement observations.
//! (´def:oracle:mock´)

pub(super) const CLAIM: &str = "sig:oracle:mock";

pub(super) fn write<T>(answer: &pn_oracle_consumer::Write<T>) -> cli_common::observation::Outcome {
    use cli_common::observation::Outcome;
    use pn_oracle_consumer::Write;
    match answer {
        Write::Success(_) => Outcome::Success,
        Write::Refused(_) => Outcome::Refusal,
        Write::Unable(_) | Write::UnknownEffect => Outcome::Error,
    }
}

pub(super) fn read<T>(answer: &pn_oracle_consumer::Read<T>) -> cli_common::observation::Outcome {
    use cli_common::observation::Outcome;
    use pn_oracle_consumer::Read;
    match answer {
        Read::Ready(_) | Read::NoReading => Outcome::Success,
        Read::Refused(_) => Outcome::Refusal,
        Read::Unable(_) => Outcome::Error,
    }
}
