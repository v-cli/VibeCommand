pub fn humanize_error(raw_error: &str, _language: &str) -> String {
    let lower = raw_error.to_lowercase();
    if lower.contains("eacces")
        || lower.contains("permission denied")
        || lower.contains("access is denied")
    {
        "Permission denied.\nReason: this command needs elevated privileges.\nSuggestion: run it again as Administrator.".to_string()
    } else if lower.contains("not found")
        || lower.contains("is not recognized")
        || lower.contains("commandnotfoundexception")
    {
        "Command not found.\nReason: the executable is missing or not available in PATH.\nSuggestion: verify the command name and install the required tool.".to_string()
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "Request timed out.\nReason: the network is slow or the target service did not respond in time.\nSuggestion: try again later or check your network and proxy settings.".to_string()
    } else if lower.contains("401")
        || lower.contains("unauthorized")
        || lower.contains("invalid api key")
        || lower.contains("api key not valid")
        || lower.contains("api_key_invalid")
    {
        "Authentication failed.\nReason: the API key is missing, invalid, or mismatched with the current provider.\nSuggestion: run `vc config --show` to verify the active profile and key source.".to_string()
    } else if lower.contains("403") || lower.contains("forbidden") {
        "Request forbidden.\nReason: your account does not have access to this resource or model.\nSuggestion: check the model name, permissions, and base URL.".to_string()
    } else if lower.contains("dns")
        || lower.contains("name or service not known")
        || lower.contains("no such host")
        || lower.contains("failed to lookup address information")
    {
        "Could not resolve the server address.\nReason: the domain is unreachable, the network is failing, or the base URL is wrong.\nSuggestion: verify connectivity and the configured base URL.".to_string()
    } else {
        format!("Execution failed.\nRaw error: {raw_error}")
    }
}
