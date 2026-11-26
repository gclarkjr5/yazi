use std::{error::Error as _, io};

/// Converts an OpenDAL error into a short, readable message such as
/// `Access denied (AuthorizationFailure): Server failed to authenticate the request`.
///
/// OpenDAL's own `Display` includes the request URI and response headers, and its
/// message is the provider's error struct in `Debug` form, so the provider's code
/// and message are extracted from it. The full error is kept in the debug log.
pub(super) fn error(e: ::opendal::Error) -> io::Error {
	yazi_macro::debug!("OpenDAL error: {e}");

	let summary = match e.kind() {
		::opendal::ErrorKind::NotFound => "Not found",
		::opendal::ErrorKind::PermissionDenied => "Access denied",
		::opendal::ErrorKind::ConfigInvalid => "Invalid configuration",
		::opendal::ErrorKind::RateLimited => "Rate limited",
		::opendal::ErrorKind::Unsupported => "Unsupported",
		_ => "Request failed",
	};

	let raw = e.message();
	let code = field(raw, "code: \"").or_else(|| field(raw, "reason: \""));
	let detail = field(raw, "message: \"").map(trim_request_info).unwrap_or(raw);

	let message = if let Some(code) = code {
		format!("{summary} ({code}): {detail}")
	} else if let Some(cause) = root_cause(&e) {
		// e.g. "send http request: Connection refused (os error 111)"
		format!("{summary}: {detail}: {cause}")
	} else {
		format!("{summary}: {detail}")
	};
	io::Error::new(io::Error::from(e).kind(), message)
}

/// The innermost source of an error without a provider response, such as a
/// refused connection or a DNS failure.
fn root_cause(e: &::opendal::Error) -> Option<String> {
	let mut source = e.source()?;
	while let Some(next) = source.source() {
		source = next;
	}
	Some(source.to_string())
}

pub(crate) fn read_only() -> io::Error {
	io::Error::new(io::ErrorKind::ReadOnlyFilesystem, "OpenDAL VFS is read-only")
}

/// The first `key: "value"` in a `Debug`-formatted provider error.
fn field<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
	let start = raw.find(key)? + key.len();
	let rest = &raw[start..];

	let mut escaped = false;
	for (i, c) in rest.char_indices() {
		match c {
			'\\' => escaped = !escaped,
			'"' if !escaped => return Some(&rest[..i]).filter(|s| !s.is_empty()),
			_ => escaped = false,
		}
	}
	None
}

/// Azure appends `\nRequestId:… Time:…` to its messages; drop that suffix.
fn trim_request_info(detail: &str) -> &str {
	let detail = detail.split("RequestId:").next().unwrap_or(detail).trim_end();
	detail.strip_suffix("\\n").unwrap_or(detail).trim_end()
}
