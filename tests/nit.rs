//! NIT parsing and DIAN check-digit tests.
//!
//! The reference vectors come from the frozen table in the README. The
//! degenerate ones (`0`, `1`, `9`) are there on purpose: they are the inputs
//! that expose an off-by-one in the weight alignment, because a single digit
//! only touches `WEIGHTS[0]`.

use dian_ubl::nit::{MAX_NIT_DIGITS, Nit, NitError, WEIGHTS, check_digit, verify};

/// The frozen `base -> check digit` table from the contract.
const VECTORS: [(&str, u8); 9] = [
    ("800197268", 4),
    ("900373115", 3),
    ("901234567", 7),
    ("830067907", 4),
    ("811021438", 4),
    ("79986152", 1),
    ("1", 8),
    ("9", 6),
    ("0", 0),
];

#[test]
fn weights_are_the_published_dian_table() {
    assert_eq!(
        WEIGHTS,
        [3, 7, 13, 17, 19, 23, 29, 37, 41, 43, 47, 53, 59, 67, 71],
        "the weight table is public and fixed; changing it changes every check digit"
    );
    assert_eq!(
        MAX_NIT_DIGITS, 15,
        "the weight table bounds the number of base digits"
    );
}

#[test]
fn check_digit_matches_every_reference_vector() {
    for (base, expected) in VECTORS {
        let got = check_digit(base)
            .unwrap_or_else(|e| panic!("check_digit(`{base}`) must succeed, got error: {e}"));
        assert_eq!(
            got, expected,
            "check_digit(`{base}`) must be {expected}, got {got}"
        );
    }
}

#[test]
fn check_digit_is_always_a_single_decimal_digit() {
    // Sweeping a few hundred bases is cheap and catches a `11 - r` branch that
    // forgets the `r < 2` special case (which would produce 10 or 11).
    for n in 0_u32..500 {
        let base = n.to_string();
        let dv = check_digit(&base)
            .unwrap_or_else(|e| panic!("check_digit(`{base}`) must succeed, got: {e}"));
        assert!(
            dv <= 9,
            "check_digit(`{base}`) returned {dv}, outside 0..=9"
        );
    }
}

#[test]
fn leading_zeros_do_not_change_the_check_digit() {
    // The weights align from the right, so padding on the left is inert. A
    // left-to-right implementation gets this wrong.
    for padded in ["0900373115", "00900373115", "000000900373115"] {
        let dv = check_digit(padded)
            .unwrap_or_else(|e| panic!("check_digit(`{padded}`) must succeed, got: {e}"));
        assert_eq!(
            dv, 3,
            "`{padded}` must have the same check digit as `900373115`, i.e. 3"
        );
    }
}

#[test]
fn fifteen_digits_are_accepted_and_sixteen_are_not() {
    let fifteen = "123456789012345";
    assert_eq!(fifteen.len(), 15);
    check_digit(fifteen).expect("15 digits is exactly the limit and must be accepted");

    let sixteen = "1234567890123456";
    assert_eq!(
        check_digit(sixteen),
        Err(NitError::TooLong { found: 16, max: 15 }),
        "16 digits exceeds the weight table and must report TooLong{{found:16,max:15}}"
    );
}

#[test]
fn empty_input_and_separators_only_are_both_empty() {
    assert_eq!(
        Nit::parse(""),
        Err(NitError::Empty),
        "an empty string carries no digits"
    );
    for separators_only in ["...", "   ", ". . ."] {
        assert_eq!(
            Nit::parse(separators_only),
            Err(NitError::Empty),
            "`{separators_only}` strips down to nothing, so it is Empty, not InvalidCharacter"
        );
    }
}

#[test]
fn invalid_character_offset_is_a_byte_offset_into_the_original_input() {
    // The trap: reporting the offset inside the already-cleaned string. In
    // `900.A73115` the `A` sits at byte 4 of the input but at byte 3 of the
    // digits-only form.
    assert_eq!(
        Nit::parse("90A373115"),
        Err(NitError::InvalidCharacter {
            character: 'A',
            offset: 2
        }),
        "the offset must point into the original input"
    );
    assert_eq!(
        Nit::parse("900.A73115"),
        Err(NitError::InvalidCharacter {
            character: 'A',
            offset: 4
        }),
        "separators still occupy bytes in the original input"
    );
}

#[test]
fn accepted_separators_are_stripped_and_the_base_keeps_only_digits() {
    for spelling in [
        "900373115-3",
        "900.373.115-3",
        "900 373 115 - 3",
        "900.373.115 - 3",
    ] {
        let nit = Nit::parse(spelling)
            .unwrap_or_else(|e| panic!("`{spelling}` must parse as a NIT, got error: {e}"));
        assert_eq!(
            nit.base(),
            "900373115",
            "`{spelling}` must reduce to the bare digits"
        );
        assert_eq!(nit.check_digit(), 3);
    }
}

#[test]
fn parse_without_a_check_digit_computes_it() {
    let nit = Nit::parse("900373115").expect("a bare base must parse");
    assert_eq!(nit.check_digit(), 3, "the check digit must be derived");
    assert_eq!(nit.base(), "900373115");
}

#[test]
fn parse_rejects_a_wrong_check_digit() {
    assert_eq!(
        Nit::parse("900373115-9"),
        Err(NitError::CheckDigitMismatch {
            expected: 3,
            found: 9
        }),
        "a declared check digit that disagrees must be reported with both values"
    );
}

#[test]
fn malformed_check_digits_are_distinguished_from_mismatches() {
    let cases = [
        ("900373115-", ""),
        ("900373115-33", "33"),
        ("900373115-a", "a"),
    ];
    for (input, remainder) in cases {
        assert_eq!(
            Nit::parse(input),
            Err(NitError::MalformedCheckDigit(remainder.to_owned())),
            "`{input}` must report MalformedCheckDigit(`{remainder}`), not a mismatch"
        );
    }
}

#[test]
fn leading_zeros_are_preserved_in_base() {
    let nit = Nit::parse("0900373115-3").expect("a zero-padded NIT must parse");
    assert_eq!(
        nit.base(),
        "0900373115",
        "the base echoes the digits as written; padding is not normalised away"
    );
    assert_eq!(nit.check_digit(), 3);
}

#[test]
fn from_base_never_reports_a_mismatch_but_from_parts_does() {
    let derived = Nit::from_base("900373115").expect("from_base must succeed on valid digits");
    assert_eq!(derived.check_digit(), 3);

    let agreed = Nit::from_parts("900373115", 3).expect("from_parts must accept the correct digit");
    assert_eq!(agreed, derived, "both routes must build the same NIT");

    assert_eq!(
        Nit::from_parts("900373115", 9),
        Err(NitError::CheckDigitMismatch {
            expected: 3,
            found: 9
        }),
        "from_parts is the checking constructor"
    );
}

#[test]
fn from_base_rejects_non_digits_and_over_long_input() {
    assert_eq!(
        Nit::from_base(""),
        Err(NitError::Empty),
        "from_base has nothing to compute from"
    );
    assert_eq!(
        Nit::from_base("1234567890123456"),
        Err(NitError::TooLong { found: 16, max: 15 })
    );
    assert!(
        matches!(
            Nit::from_base("90A373115"),
            Err(NitError::InvalidCharacter { character: 'A', .. })
        ),
        "from_base must reject letters"
    );
}

#[test]
fn formatted_and_display_agree_on_the_canonical_rendering() {
    let nit = Nit::parse("900.373.115-3").expect("the dotted form must parse");
    assert_eq!(
        nit.formatted(),
        "900373115-3",
        "the canonical rendering is `base-dv`, no dots"
    );
    assert_eq!(
        nit.to_string(),
        nit.formatted(),
        "Display must be exactly formatted()"
    );
}

#[test]
fn verify_accepts_the_right_digit_and_rejects_the_wrong_one() {
    for (base, dv) in VECTORS {
        verify(base, dv).unwrap_or_else(|e| panic!("verify(`{base}`, {dv}) must succeed: {e}"));
        let wrong = if dv == 9 { 0 } else { dv + 1 };
        assert_eq!(
            verify(base, wrong),
            Err(NitError::CheckDigitMismatch {
                expected: dv,
                found: wrong
            }),
            "verify(`{base}`, {wrong}) must report the mismatch"
        );
    }
}

#[test]
fn check_digit_matches_a_straightforward_reimplementation_of_the_algorithm() {
    // An independent implementation of the published rule. If both agree on a
    // few hundred inputs, the production one is not accidentally reversed.
    fn reference(base: &str) -> u32 {
        let sum: u32 = base
            .bytes()
            .rev()
            .enumerate()
            .map(|(i, b)| u32::from(b - b'0') * WEIGHTS[i])
            .sum();
        let r = sum % 11;
        if r < 2 { r } else { 11 - r }
    }

    for n in (0_u64..1_000_000).step_by(9_973) {
        let base = n.to_string();
        let got = check_digit(&base)
            .unwrap_or_else(|e| panic!("check_digit(`{base}`) must succeed, got: {e}"));
        let expected = reference(&base);
        assert_eq!(
            u32::from(got),
            expected,
            "check_digit(`{base}`) returned {got}, the published algorithm gives {expected}"
        );
    }
}
