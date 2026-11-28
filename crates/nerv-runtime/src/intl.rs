//! Locale-aware string comparison for `Intl.Collator` and `localeCompare`, by ICU4X's
//! collator with its built-in data. A collator is made once for each locale and set of
//! options, and kept.

use std::cell::RefCell;
use std::cmp::Ordering;

use icu_collator::options::{AlternateHandling, CaseLevel, CollatorOptions, Strength};
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};
use icu_locale_core::Locale;
use nerv_engine::{OpError, Value};

#[derive(Default)]
pub struct Collators {
    made: RefCell<Vec<(String, CollatorBorrowed<'static>)>>,
}

impl Collators {
    /// The id of the collator for `locale` with ECMA-402's options, made on first use. A
    /// locale ICU cannot read falls back to the root order, as engines do.
    pub fn get(
        &self,
        locale: &str,
        sensitivity: &str,
        numeric: bool,
        ignore_punctuation: bool,
    ) -> Result<Value, OpError> {
        let key = format!("{locale}|{sensitivity}|{numeric}|{ignore_punctuation}");

        if let Some(index) = self.made.borrow().iter().position(|(each, _)| *each == key) {
            return Ok(Value::Number(index as f64));
        }

        let parsed = Locale::try_from_str(locale).unwrap_or(Locale::UNKNOWN);
        let mut preferences = CollatorPreferences::from(&parsed);

        if numeric {
            preferences.numeric_ordering = Some(CollationNumericOrdering::True);
        }

        let mut options = CollatorOptions::default();

        // ECMA-402's sensitivities, as ICU levels.
        match sensitivity {
            "base" => options.strength = Some(Strength::Primary),
            "accent" => options.strength = Some(Strength::Secondary),
            "case" => {
                options.strength = Some(Strength::Primary);
                options.case_level = Some(CaseLevel::On);
            }
            _ => options.strength = Some(Strength::Tertiary),
        }

        if ignore_punctuation {
            options.alternate_handling = Some(AlternateHandling::Shifted);
        }

        let collator = Collator::try_new(preferences, options).map_err(|error| {
            OpError::new("ERR_INTL", format!("no collator for {locale}: {error}"))
        })?;

        let mut made = self.made.borrow_mut();

        made.push((key, collator));

        Ok(Value::Number((made.len() - 1) as f64))
    }

    pub fn compare(&self, id: usize, left: &str, right: &str) -> Result<Value, OpError> {
        let made = self.made.borrow();
        let (_, collator) = made
            .get(id)
            .ok_or_else(|| OpError::new("ERR_INTL", "no such collator"))?;

        let order = match collator.compare(left, right) {
            Ordering::Less => -1.0,
            Ordering::Equal => 0.0,
            Ordering::Greater => 1.0,
        };

        Ok(Value::Number(order))
    }
}
