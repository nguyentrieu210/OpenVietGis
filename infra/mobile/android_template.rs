//! Apply pinned FRB/Flutter Android Gradle template changes during host generation.
use std::{env, fs, io, path::PathBuf};

const PACKAGING: &str = r#"    packaging {
        jniLibs {
            excludes += setOf("lib/armeabi/**", "lib/armeabi-v7a/**", "lib/x86/**", "lib/x86_64/**", "lib/mips/**", "lib/mips64/**", "lib/riscv64/**")
        }
    }
"#;

fn compile_sdk(source: &str) -> Result<String, &'static str> {
    let mut result = String::with_capacity(source.len());
    let mut matches = 0;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_matches([' ', '\t', '\n']);
        let mut words = trimmed.split([' ', '\t']).filter(|part| !part.is_empty());
        if words.next() == Some("compileSdkVersion")
            && matches!(words.next(), Some("33" | "36"))
            && words.next().is_none()
        {
            matches += 1;
            let offset = line.find(trimmed).unwrap() + trimmed.len() - 2;
            result.push_str(&line[..offset]);
            result.push_str("36");
            result.push_str(&line[offset + 2..]);
        } else {
            result.push_str(line);
        }
    }
    if matches != 1 {
        return Err("unexpected FRB compileSdk declaration");
    }
    Ok(result)
}

fn arm64(source: &str) -> Result<String, &'static str> {
    let marker = "    defaultConfig {\n";
    if source.matches(marker).count() != 1 {
        return Err("unexpected Android app template");
    }
    if source.contains(PACKAGING) {
        return Ok(source.to_owned());
    }
    if source.contains("jniLibs {") || source.contains("packaging {") {
        return Err("existing packaging configuration requires review");
    }
    Ok(source.replacen(marker, &format!("{PACKAGING}\n{marker}"), 1))
}

fn cargokit(source: &str) -> Result<String, &'static str> {
    let task = "abstract class CargoKitBuildTask extends DefaultTask {";
    if source.matches(task).count() != 1 || source.matches("project.exec {").count() != 2 {
        return Err("unexpected CargoKit source");
    }
    let result = source.replacen("import java.nio.file.Paths", "import java.nio.file.Paths\nimport javax.inject.Inject\nimport org.gradle.process.ExecOperations", 1)
        .replacen(task, &format!("{task}\n    @Inject\n    abstract ExecOperations getExecOperations()\n"), 1)
        .replace("project.exec {", "execOperations.exec {")
        .replace("if (buildType == \"debug\") {\n                platforms.add(\"android-x86\")\n                platforms.add(\"android-x64\")\n            }", "");
    Ok(result)
}

fn survey_permissions(source: &str) -> Result<String, &'static str> {
    let marker = "<application";
    if source.matches(marker).count() != 1 {
        return Err("unexpected manifest template");
    }
    let mut permissions = String::new();
    for permission in ["ACCESS_COARSE_LOCATION", "ACCESS_FINE_LOCATION", "INTERNET"] {
        let name = format!("android.permission.{permission}");
        if !source.contains(&format!("android:name=\"{name}\"")) {
            permissions.push_str(&format!(
                "<uses-permission android:name=\"{name}\" />\n    "
            ));
        }
    }
    Ok(source.replacen(marker, &(permissions + marker), 1))
}

fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let invalid = |s| io::Error::new(io::ErrorKind::InvalidInput, s);
    let kind = args.next().ok_or_else(|| invalid("expected patch name"))?;
    let path = PathBuf::from(args.next().ok_or_else(|| invalid("expected Gradle file"))?);
    if args.next().is_some() {
        return Err(invalid("unexpected extra argument"));
    }
    let original = fs::read_to_string(&path)?;
    let source = original.replace("\r\n", "\n").replace('\r', "\n");
    let result = match kind.to_str() {
        Some("compile-sdk") => compile_sdk(&source),
        Some("arm64") => arm64(&source),
        Some("survey-permissions") => survey_permissions(&source),
        Some("cargokit") => cargokit(&source),
        _ => Err("unknown Android template patch"),
    }
    .map_err(invalid)?;
    let result = if cfg!(windows) {
        result.replace('\n', "\r\n")
    } else {
        result
    };
    if result != original {
        fs::write(path, result)?;
    }
    Ok(())
}

fn main() -> io::Result<()> {
    run()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn survey_is_foreground_only_and_repeatable() {
        let input = "<manifest>\n    <application />\n</manifest>";
        let output = survey_permissions(input).unwrap();
        assert_eq!(output.matches("<uses-permission ").count(), 3);
        assert!(!output.contains("BACKGROUND_LOCATION"));
        assert_eq!(survey_permissions(&output).unwrap(), output);
        assert!(survey_permissions("<manifest/>").is_err());
    }

    #[test]
    fn cargokit_requires_expected_task_and_both_exec_calls() {
        let input = "import java.nio.file.Paths\nabstract class CargoKitBuildTask extends DefaultTask {\nproject.exec {\n}\nproject.exec {\n}\n}";
        let output = cargokit(input).unwrap();
        assert_eq!(output.matches("execOperations.exec {").count(), 2);
        assert!(output.contains("abstract ExecOperations getExecOperations()"));
        assert!(cargokit(&output).is_err());
        assert!(cargokit(&input.replacen("project.exec {", "", 1)).is_err());
    }
    #[test]
    fn pinned_sdk_changes_only_compile_target() {
        let source =
            "android {\n\tcompileSdkVersion  33 \t\n    defaultConfig { minSdkVersion 19 }\n}\n";
        let expected = source.replace(" 33", " 36");
        assert_eq!(compile_sdk(source).unwrap(), expected);
        assert_eq!(compile_sdk(&expected).unwrap(), expected);
        for invalid in [
            "compileSdkVersion 32",
            "compileSdk = 33",
            "compileSdkVersion 33\ncompileSdkVersion 36",
        ] {
            assert!(compile_sdk(invalid).is_err());
        }
    }
    #[test]
    fn arm64_keeps_default_config_and_rejects_existing_packaging() {
        let source =
            "android {\n    defaultConfig {\n        minSdk = flutter.minSdkVersion\n    }\n}\n";
        let output = arm64(source).unwrap();
        assert!(output.contains("lib/armeabi-v7a/**") && output.contains("lib/x86_64/**"));
        assert!(!output.contains("lib/arm64-v8a/**"));
        assert!(output.contains(source.split_once('\n').unwrap().1));
        assert_eq!(arm64(&output).unwrap(), output);
        assert!(arm64("android {\n    packaging {\n    }\n    defaultConfig {\n    }\n}").is_err());
    }
}
