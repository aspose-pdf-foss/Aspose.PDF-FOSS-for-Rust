//! `Aspose.Pdf.Forms.SignatureCustomAppearance` — the visual
//! appearance options for a signature, per
//! `capabilities/signature_custom_appearance.yaml`.
//!
//! What a signed signature field shows: its text, font, colours and
//! rotation (`signature_appearance`). The defaults are the reference
//! implementation's, measured. `Culture` (`System.Globalization.CultureInfo`)
//! is dropped.
//!
//! The text is drawn in a standard font: Arial, Helvetica and an empty
//! family in Helvetica, Courier New and Courier in Courier, Times New
//! Roman and Times in Times-Roman. Any other family refuses the
//! signature. A character outside WinAnsiEncoding is drawn as `?`; the
//! signature dictionary keeps the text whole. `is_foreground_image` is
//! stored and not read: a signature here has no image.

use crate::public::color::Color;
use crate::public::rotation::Rotation;
use crate::public::subject_name_elements::SubjectNameElements;

/// The visual appearance options for a digital signature.
#[derive(Debug, Clone, PartialEq)]
pub struct SignatureCustomAppearance {
    is_foreground_image: bool,
    font_family_name: String,
    font_size: f64,
    foreground_color: Color,
    background_color: Color,
    /// Whether the background was set: only then is it painted.
    background_set: bool,
    show_contact_info: bool,
    show_reason: bool,
    show_location: bool,
    contact_info_label: String,
    reason_label: String,
    location_label: String,
    digital_signed_label: String,
    use_digital_subject_format: bool,
    digital_subject_format: Vec<SubjectNameElements>,
    date_signed_at_label: String,
    date_time_local_format: String,
    date_time_format: String,
    rotation: Rotation,
}

impl Default for SignatureCustomAppearance {
    fn default() -> Self {
        Self {
            is_foreground_image: false,
            font_family_name: "Arial".to_string(),
            font_size: 10.0,
            foreground_color: Color::from_argb_rgb(0x4D, 0x80, 0xFF),
            background_color: Color::white(),
            background_set: false,
            show_contact_info: true,
            show_reason: true,
            show_location: true,
            contact_info_label: "Contact".to_string(),
            reason_label: "Reason".to_string(),
            location_label: "Location".to_string(),
            digital_signed_label: "Digitally signed by".to_string(),
            use_digital_subject_format: false,
            digital_subject_format: vec![
                SubjectNameElements::CN,
                SubjectNameElements::O,
                SubjectNameElements::L,
                SubjectNameElements::OU,
                SubjectNameElements::S,
                SubjectNameElements::C,
            ],
            date_signed_at_label: "Date".to_string(),
            date_time_local_format: "yyyy.MM.dd HH:mm:ss zzz".to_string(),
            date_time_format: "yyyy.MM.dd HH:mm:ss".to_string(),
            rotation: Rotation::None,
        }
    }
}

macro_rules! prop {
    ($get:ident, $set:ident, $ty:ty, $doc:literal) => {
        #[doc = $doc]
        pub fn $get(&self) -> $ty {
            self.$get
        }
        #[doc = concat!("Set the ", $doc)]
        pub fn $set(&mut self, value: $ty) {
            self.$get = value;
        }
    };
}

macro_rules! str_prop {
    ($get:ident, $set:ident, $doc:literal) => {
        #[doc = $doc]
        pub fn $get(&self) -> &str {
            &self.$get
        }
        #[doc = concat!("Set the ", $doc)]
        pub fn $set(&mut self, value: String) {
            self.$get = value;
        }
    };
}

impl SignatureCustomAppearance {
    /// Construct default appearance options.
    pub fn new() -> Self {
        Self::default()
    }

    prop!(is_foreground_image, set_is_foreground_image, bool, "whether the appearance image is drawn in the foreground.");
    str_prop!(font_family_name, set_font_family_name, "appearance font family name.");
    prop!(font_size, set_font_size, f64, "appearance font size.");
    prop!(foreground_color, set_foreground_color, Color, "foreground colour.");
    /// The background colour: white unless set. Painted under the text
    /// only once set — even to white; at the default the page shows
    /// through, as on the reference implementation.
    pub fn background_color(&self) -> Color {
        self.background_color
    }
    /// Set the background colour, which is then painted.
    pub fn set_background_color(&mut self, value: Color) {
        self.background_color = value;
        self.background_set = true;
    }
    prop!(show_contact_info, set_show_contact_info, bool, "whether the contact info is shown.");
    prop!(show_reason, set_show_reason, bool, "whether the reason is shown.");
    prop!(show_location, set_show_location, bool, "whether the location is shown.");
    str_prop!(contact_info_label, set_contact_info_label, "contact-info label.");
    str_prop!(reason_label, set_reason_label, "reason label.");
    str_prop!(location_label, set_location_label, "location label.");
    str_prop!(digital_signed_label, set_digital_signed_label, "digitally-signed label.");
    prop!(use_digital_subject_format, set_use_digital_subject_format, bool, "whether the digital-subject format is used.");
    str_prop!(date_signed_at_label, set_date_signed_at_label, "date-signed-at label.");
    str_prop!(
        date_time_local_format,
        set_date_time_local_format,
        "local date/time format — for the current time, which this crate never shows: a signature with no date has no date line."
    );
    str_prop!(
        date_time_format,
        set_date_time_format,
        "date/time format of the signature's date: `yyyy yy MM M dd d HH H hh h mm m ss s`, quoted text literally."
    );
    prop!(rotation, set_rotation, Rotation, "appearance rotation.");

    /// The subject-name elements shown in the digital-subject format.
    pub fn digital_subject_format(&self) -> &[SubjectNameElements] {
        &self.digital_subject_format
    }
    /// Set the subject-name elements shown in the digital-subject
    /// format.
    pub fn set_digital_subject_format(&mut self, value: Vec<SubjectNameElements>) {
        self.digital_subject_format = value;
    }

    /// These options as the appearance builder takes them, or why they
    /// cannot be drawn.
    pub(crate) fn resolve(&self) -> Result<crate::internal::signature_appearance::Options, String> {
        let font = crate::internal::signature_appearance::standard_font(&self.font_family_name)
            .ok_or_else(|| format!("font {} was not found", self.font_family_name))?;
        Ok(crate::internal::signature_appearance::Options {
            font,
            size: if self.font_size > 0.0 { self.font_size } else { 10.0 },
            foreground: self.foreground_color.rgb(),
            background: self.background_set.then(|| self.background_color.rgb()),
            show_reason: self.show_reason,
            show_location: self.show_location,
            show_contact: self.show_contact_info,
            signed_label: self.digital_signed_label.clone(),
            date_label: self.date_signed_at_label.clone(),
            reason_label: self.reason_label.clone(),
            location_label: self.location_label.clone(),
            contact_label: self.contact_info_label.clone(),
            subject_format: self.use_digital_subject_format.then(|| {
                self.digital_subject_format
                    .iter()
                    .map(|e| match e {
                        SubjectNameElements::CN => "CN",
                        SubjectNameElements::O => "O",
                        SubjectNameElements::L => "L",
                        SubjectNameElements::OU => "OU",
                        SubjectNameElements::S => "S",
                        SubjectNameElements::C => "C",
                        SubjectNameElements::E => "E",
                    })
                    .collect()
            }),
            date_format: self.date_time_format.clone(),
            quarter_turns: match self.rotation {
                Rotation::None => 0,
                Rotation::On90 => 1,
                Rotation::On180 => 2,
                Rotation::On270 => 3,
            },
            show_text: true,
        })
    }
}
