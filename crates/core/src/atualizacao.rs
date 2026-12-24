//! Peças puras da atualização automática via GitHub Releases
//! (mesmo desenho do Muse Browser): comparar versão, validar o
//! repositório, extrair o host de uma URL e conferir SHA-256.

/// Host de uma URL, sem userinfo nem porta.
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    // Drop userinfo and port: google.com@evil.com is evil.com.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(end) = authority.strip_prefix('[').and_then(|a| a.find(']')) {
        &authority[..end + 2]
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    host.trim_start_matches("www.").to_string()
}

pub fn parse_version(text: &str) -> Option<Vec<u64>> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let core = text.split('-').next().unwrap_or("");
    if core.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in core.split('.') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        parts.push(part.parse::<u64>().ok()?);
    }
    Some(parts)
}

/// True quando `candidate` (tag da release) é estritamente mais novo
/// que `current`. Componentes faltando contam zero.
pub fn version_is_newer(candidate_tag: &str, current_version: &str) -> bool {
    let (Some(candidate), Some(current)) = (
        parse_version(candidate_tag),
        parse_version(current_version),
    ) else {
        return false;
    };
    let len = candidate.len().max(current.len());
    for i in 0..len {
        let a = candidate.get(i).copied().unwrap_or(0);
        let b = current.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    !is_prerelease(candidate_tag) && is_prerelease(current_version)
}

fn is_prerelease(version: &str) -> bool {
    version.trim().trim_start_matches(['v', 'V']).contains('-')
}

/// "owner/repo" seguro para interpolar na URL da API do GitHub.
pub fn is_valid_github_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.trim().split_once('/') else {
        return false;
    };
    let ok = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && !part.starts_with(['.', '-'])
            && !part.ends_with(['.', '-'])
            && !part.contains("..")
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    ok(owner) && ok(name) && !name.contains('/')
}

/// SHA-256 em hexadecimal minúsculo, para conferir o .exe baixado
/// contra o arquivo .sha256 da release.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versao_mais_nova() {
        assert!(version_is_newer("v0.2.2", "0.2.1"));
        assert!(version_is_newer("v0.3.0", "0.2.9"));
        assert!(!version_is_newer("v0.2.1", "0.2.1"));
        assert!(!version_is_newer("v0.2.0", "0.2.1"));
        assert!(!version_is_newer("lixo", "0.2.1"));
    }

    #[test]
    fn repo_valido() {
        assert!(is_valid_github_repo("joseleandro200500-png/MuseCompactador"));
        assert!(!is_valid_github_repo("../etc/passwd"));
        assert!(!is_valid_github_repo("sem-barra"));
        assert!(!is_valid_github_repo("a/b/c"));
    }

    #[test]
    fn host_sem_truque() {
        assert_eq!(host_of("https://api.github.com/repos/x"), "api.github.com");
        assert_eq!(host_of("https://github.com@evil.com/x"), "evil.com");
    }

    #[test]
    fn sha256_conhecido() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
