use anyhow::Result;
use async_trait::async_trait;

use super::{
    build_agent_system_prompt, build_command_system_prompt, build_explain_system_prompt,
    build_result_prompt, build_result_system_prompt, clean_text_output,
};

#[async_trait(?Send)]
pub trait AiProvider {
    async fn complete(&self, prompt: &str, system_prompt: &str) -> Result<String>;

    async fn generate_command(&self, prompt: &str, language: &str) -> Result<String> {
        let system_prompt = build_command_system_prompt(language);
        let response = self.complete(prompt, system_prompt.as_ref()).await?;
        Ok(clean_text_output(&response))
    }

    async fn explain_command(&self, command: &str, language: &str) -> Result<String> {
        let system_prompt = build_explain_system_prompt(language);
        let response = self.complete(command, system_prompt.as_ref()).await?;
        Ok(clean_text_output(&response))
    }

    async fn interpret_command_result(
        &self,
        input: &str,
        command: &str,
        exit_code: i32,
        stdout: &str,
        stderr: &str,
        language: &str,
    ) -> Result<String> {
        let system_prompt = build_result_system_prompt(language);
        let prompt = build_result_prompt(input, command, exit_code, stdout, stderr);
        let response = self.complete(&prompt, system_prompt.as_ref()).await?;
        Ok(clean_text_output(&response))
    }

    async fn agent_reply(&self, prompt: &str, language: &str) -> Result<String> {
        let system_prompt = build_agent_system_prompt(language);
        let response = self.complete(prompt, system_prompt.as_ref()).await?;
        Ok(clean_text_output(&response))
    }
}
