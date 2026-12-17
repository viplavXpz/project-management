//! A company's industry in a few plain words, from the codes Apollo's free contact search gives
//! (`naics_codes`, `sic_codes`): Apollo's industry text is not in that answer, and fetching it
//! spends credits (owner, 16 Dec 2026: free facts only).
//!
//! The NAICS code is read first, longest known prefix wins (4, then 3, then 2 digits); the SIC
//! code is the fallback. Unknown codes give nothing rather than a guess.

/// The industry label for these codes, or `None` when neither names a sector we know.
pub fn industry_label(naics: Option<&str>, sic: Option<&str>) -> Option<&'static str> {
    naics
        .and_then(|c| longest(c, NAICS))
        .or_else(|| sic.and_then(|c| longest(c, SIC)))
}

/// The label of the longest prefix of `code` (digits only) found in `table`.
fn longest(code: &str, table: &[(&str, &'static str)]) -> Option<&'static str> {
    let digits: String = code.chars().filter(char::is_ascii_digit).take(6).collect();
    (2..=digits.len().min(4)).rev().find_map(|n| {
        let prefix = &digits[..n];
        table.iter().find(|(k, _)| *k == prefix).map(|(_, v)| *v)
    })
}

/// NAICS (2022) sectors, with the subsectors a studio's clients often fall in.
const NAICS: &[(&str, &str)] = &[
    ("11", "Agriculture"),
    ("21", "Mining, oil and gas"),
    ("22", "Utilities"),
    ("23", "Construction"),
    ("31", "Manufacturing"),
    ("32", "Manufacturing"),
    ("33", "Manufacturing"),
    ("311", "Food"),
    ("312", "Beverages"),
    ("313", "Textiles"),
    ("314", "Textiles"),
    ("315", "Apparel"),
    ("316", "Leather and footwear"),
    ("321", "Wood products"),
    ("322", "Paper and packaging"),
    ("323", "Printing"),
    ("324", "Petroleum products"),
    ("325", "Chemicals"),
    ("3254", "Pharmaceuticals"),
    ("3256", "Personal care and cleaning products"),
    ("326", "Plastics and rubber"),
    ("327", "Glass, cement and ceramics"),
    ("331", "Metals"),
    ("332", "Metal products"),
    ("333", "Machinery"),
    ("334", "Computers and electronics"),
    ("335", "Electrical equipment and appliances"),
    ("3352", "Household appliances"),
    ("336", "Vehicles and transport equipment"),
    ("3361", "Motor vehicles"),
    ("3363", "Auto parts"),
    ("3364", "Aerospace"),
    ("337", "Furniture"),
    ("339", "Medical devices and other manufacturing"),
    ("3391", "Medical devices"),
    ("42", "Wholesale"),
    ("44", "Retail"),
    ("45", "Retail"),
    ("441", "Car dealers"),
    ("444", "Building materials stores"),
    ("445", "Grocery"),
    ("449", "Furniture and electronics stores"),
    ("4541", "Online retail"),
    ("456", "Health and beauty stores"),
    ("458", "Clothing and jewellery stores"),
    ("48", "Transport and logistics"),
    ("49", "Transport and logistics"),
    ("481", "Airlines"),
    ("51", "Media and telecom"),
    ("512", "Film and music"),
    ("5121", "Film and video"),
    ("511", "Publishing"),
    ("513", "Publishing and software"),
    ("5132", "Software"),
    ("515", "Broadcasting"),
    ("516", "Broadcasting"),
    ("517", "Telecom"),
    ("518", "Data and hosting"),
    ("519", "Web and information services"),
    ("52", "Finance and insurance"),
    ("522", "Banking"),
    ("523", "Investments"),
    ("524", "Insurance"),
    ("53", "Real estate"),
    ("532", "Rental and leasing"),
    ("54", "Professional services"),
    ("5411", "Legal services"),
    ("5413", "Architecture and engineering"),
    ("5414", "Design"),
    ("5415", "IT services"),
    ("5416", "Consulting"),
    ("5418", "Advertising and marketing"),
    ("55", "Holding companies"),
    ("56", "Business support services"),
    ("61", "Education"),
    ("62", "Healthcare"),
    ("622", "Hospitals"),
    ("71", "Arts, entertainment and recreation"),
    ("711", "Performing arts and sports"),
    ("713", "Recreation"),
    ("72", "Hotels and restaurants"),
    ("721", "Hotels"),
    ("722", "Restaurants"),
    ("81", "Other services"),
    ("92", "Government"),
];

/// SIC major groups (two digits), with a few industry groups (three digits).
const SIC: &[(&str, &str)] = &[
    ("01", "Agriculture"),
    ("02", "Agriculture"),
    ("07", "Agriculture"),
    ("08", "Forestry"),
    ("09", "Fishing"),
    ("10", "Mining, oil and gas"),
    ("12", "Mining, oil and gas"),
    ("13", "Mining, oil and gas"),
    ("14", "Mining, oil and gas"),
    ("15", "Construction"),
    ("16", "Construction"),
    ("17", "Construction"),
    ("20", "Food and beverages"),
    ("21", "Tobacco"),
    ("22", "Textiles"),
    ("23", "Apparel"),
    ("24", "Wood products"),
    ("25", "Furniture"),
    ("26", "Paper and packaging"),
    ("27", "Printing and publishing"),
    ("28", "Chemicals"),
    ("283", "Pharmaceuticals"),
    ("284", "Personal care and cleaning products"),
    ("29", "Petroleum products"),
    ("30", "Plastics and rubber"),
    ("31", "Leather and footwear"),
    ("32", "Glass, cement and ceramics"),
    ("33", "Metals"),
    ("34", "Metal products"),
    ("35", "Machinery"),
    ("357", "Computers and electronics"),
    ("36", "Electronics and appliances"),
    ("363", "Household appliances"),
    ("37", "Vehicles and transport equipment"),
    ("371", "Motor vehicles"),
    ("372", "Aerospace"),
    ("38", "Instruments and medical devices"),
    ("384", "Medical devices"),
    ("39", "Other manufacturing"),
    ("40", "Transport and logistics"),
    ("41", "Transport and logistics"),
    ("42", "Transport and logistics"),
    ("44", "Transport and logistics"),
    ("45", "Airlines"),
    ("47", "Transport and logistics"),
    ("48", "Telecom"),
    ("49", "Utilities"),
    ("50", "Wholesale"),
    ("51", "Wholesale"),
    ("52", "Retail"),
    ("53", "Retail"),
    ("54", "Grocery"),
    ("55", "Car dealers"),
    ("56", "Clothing stores"),
    ("57", "Furniture and electronics stores"),
    ("58", "Restaurants"),
    ("59", "Retail"),
    ("60", "Banking"),
    ("61", "Finance"),
    ("62", "Investments"),
    ("63", "Insurance"),
    ("64", "Insurance"),
    ("65", "Real estate"),
    ("67", "Holding companies"),
    ("70", "Hotels"),
    ("72", "Personal services"),
    ("73", "Business services"),
    ("731", "Advertising and marketing"),
    ("737", "IT services"),
    ("75", "Auto services"),
    ("78", "Film and video"),
    ("79", "Entertainment and recreation"),
    ("80", "Healthcare"),
    ("806", "Hospitals"),
    ("81", "Legal services"),
    ("82", "Education"),
    ("87", "Engineering and consulting"),
    ("871", "Architecture and engineering"),
    ("874", "Consulting"),
    ("91", "Government"),
    ("92", "Government"),
    ("93", "Government"),
    ("94", "Government"),
    ("95", "Government"),
    ("96", "Government"),
    ("97", "Government"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_known_naics_prefix_wins() {
        assert_eq!(
            industry_label(Some("335220"), None),
            Some("Household appliances")
        );
        assert_eq!(
            industry_label(Some("33531"), None),
            Some("Electrical equipment and appliances")
        );
        assert_eq!(industry_label(Some("31"), None), Some("Manufacturing"));
        assert_eq!(
            industry_label(Some("541810"), None),
            Some("Advertising and marketing")
        );
        assert_eq!(industry_label(Some("3254"), None), Some("Pharmaceuticals"));
    }

    #[test]
    fn sic_is_the_fallback() {
        assert_eq!(
            industry_label(None, Some("3634")),
            Some("Household appliances")
        );
        assert_eq!(
            industry_label(Some("99"), Some("7371")),
            Some("IT services")
        );
        assert_eq!(industry_label(None, Some("2834")), Some("Pharmaceuticals"));
    }

    #[test]
    fn nothing_known_gives_nothing() {
        assert_eq!(industry_label(None, None), None);
        assert_eq!(industry_label(Some(""), Some("x")), None);
        assert_eq!(industry_label(Some("9"), None), None);
        assert_eq!(industry_label(Some("00"), Some("00")), None);
    }

    #[test]
    fn stray_characters_are_ignored() {
        assert_eq!(industry_label(Some(" 54-15 "), None), Some("IT services"));
    }
}
