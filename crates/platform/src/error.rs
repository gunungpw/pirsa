//! Typed errors for the Windows integration calls.

use std::fmt;

/// A failure from a Windows integration call.
///
/// The launcher formats these for the user, so the message keeps the Windows
/// error code when one is available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    /// `ShellExecuteW` refused to start the target.
    Shell {
        /// Verb shown in the message, such as `start` or `open`.
        operation: &'static str,
        /// Return value from `ShellExecuteW` (32 or less means failure).
        code: isize,
        /// The OS error text for the failing code.
        message: String,
    },
    /// A helper process, such as Explorer, could not be started.
    Process {
        /// Program that failed to start.
        program: &'static str,
        /// The OS error text.
        message: String,
    },
}

impl PlatformError {
    /// Builds a `Shell` error from a `ShellExecuteW` return code.
    ///
    /// `ShellExecuteW` reports failures through its return value, not the
    /// thread's last-error value, so the message must come from `code`.
    #[must_use]
    pub fn shell(operation: &'static str, code: isize) -> Self {
        let os_code = i32::try_from(code).unwrap_or_default();
        Self::Shell {
            operation,
            code,
            message: std::io::Error::from_raw_os_error(os_code).to_string(),
        }
    }
}

impl fmt::Display for PlatformError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shell {
                operation,
                code,
                message,
            } => write!(
                formatter,
                "Windows could not {operation} it (code {code}: {message})"
            ),
            Self::Process { program, message } => {
                write!(formatter, "Windows could not start {program}: {message}")
            }
        }
    }
}

impl std::error::Error for PlatformError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_keep_the_windows_code_and_program() {
        let shell = PlatformError::Shell {
            operation: "start",
            code: 2,
            message: "the system cannot find the file".to_owned(),
        };
        assert_eq!(
            shell.to_string(),
            "Windows could not start it (code 2: the system cannot find the file)"
        );

        let process = PlatformError::Process {
            program: "Explorer",
            message: "denied".to_owned(),
        };
        assert_eq!(
            process.to_string(),
            "Windows could not start Explorer: denied"
        );
    }

    #[test]
    fn shell_errors_describe_the_returned_code() {
        let PlatformError::Shell { message, .. } = PlatformError::shell("open", 2) else {
            panic!("expected a shell error");
        };

        assert!(
            message.contains("os error 2"),
            "message should come from the ShellExecuteW code, got: {message}"
        );
    }
}
