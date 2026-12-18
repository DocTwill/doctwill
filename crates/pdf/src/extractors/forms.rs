// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
/// Field flag constants from PDF Table 221.
pub mod field_flags {
    /// Field is read-only (bit 1)
    pub const READ_ONLY: u32 = 1;

    // Text field flags (PDF Table 228)

    /// Text field is a password field (bit 14)
    pub const PASSWORD: u32 = 1 << 13;

    // Button field flags (PDF Table 226)
    /// Button is a push button (bit 17)
    pub const PUSH_BUTTON: u32 = 1 << 16;

    // Choice field flags (PDF Table 230)
}
