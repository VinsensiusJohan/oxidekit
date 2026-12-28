use std::collections::HashMap;
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum TemplateError {
    #[error("Gagal membaca template {0}: {1}")]
    Read(String, std::io::Error),
    #[error("Gagal menulis hasil render {0}: {1}")]
    Write(String, std::io::Error),
}

pub fn render_str(template: &str, vars: &HashMap<&str, String>) -> String {
    let mut output = template.to_string();
    for (key, value) in vars {
        let placeholder = format!("{{{{{}}}}}", key);
        output = output.replace(&placeholder, value);
    }
    output
}

pub fn render_file<P: AsRef<Path>, Q: AsRef<Path>>(
    src: P,
    dest: Q,
    vars: &HashMap<&str, String>,
) -> Result<(), TemplateError> {
    let src_path = src.as_ref();
    let dest_path = dest.as_ref();

    let content = fs::read_to_string(src_path)
        .map_err(|e| TemplateError::Read(src_path.display().to_string(), e))?;
    let rendered = render_str(&content, vars);

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| TemplateError::Write(dest_path.display().to_string(), e))?;
    }

    fs::write(dest_path, rendered)
        .map_err(|e| TemplateError::Write(dest_path.display().to_string(), e))?;
    Ok(())
}