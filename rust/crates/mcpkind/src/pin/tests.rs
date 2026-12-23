//! The recorded answers, and the two tables of test/mcp-rules.test.js (written by Node from them).

use super::*;
use ksp_base::answers;

#[test]
fn pin_problem_answers_as_node() {
    answers::check("kinds.mcp.pin", "pinProblem", |a| {
        let argv: Vec<String> = a[0]
            .as_array()
            .ok_or("no argv")?
            .iter()
            .filter_map(|w| w.as_str().map(str::to_owned))
            .collect();
        Ok(pin_problem(&argv).map_or(serde_json::Value::Null, Into::into))
    });
}

fn problem(json: &str) -> Option<String> {
    let argv = ksp_base::js::parse(json).unwrap();
    let argv: Vec<String> = argv
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w.as_str().map(str::to_owned))
        .collect();
    pin_problem(&argv)
}

#[test]
fn every_form_that_is_accepted() {
    for argv in [
        r#"["npx","-y","mcp-server-x@1.2.3"]"#,
        r#"["/opt/bin/NPX","-y","mcp-server-x@1.2.3"]"#,
        r#"["/usr/local/bin/npx","--yes","@scope/server@1.2.3-beta.1+build.5"]"#,
        r#"["npx","-q","--","server@0.0.1"]"#,
        r#"["npx","-p","server@1.0.0","-p","@scope/other@2.0.0","server-bin","--flag","x"]"#,
        r#"["npx","--package=server@1.0.0","server-bin"]"#,
        r#"["npx","--no","server@1.0.0"]"#,
        r#"["bunx","--bun","server@1.0.0"]"#,
        r#"["bunx","--silent","--verbose","--no-install","-p","server@1.0.0","cmd"]"#,
        r#"["uvx","mcp-atlassian@0.24.8"]"#,
        r#"["uvx","pkg[extra,two]@1.2.3rc1"]"#,
        r#"["uvx","--from","mcp-atlassian==0.24.8","mcp-atlassian"]"#,
        r#"["uvx","--from=pkg@1.2.3.post1","--with","dep==2.0","--with=other==1.0.dev3","cmd","--any","arg"]"#,
        r#"["uvx","--python","3.12","-p","3.12","--exclude-newer","2026-11-01","--isolated","--no-cache","-n","-q","--quiet","-v","--verbose","--offline","--refresh","--no-progress","--native-tls","pkg@1.0"]"#,
        r#"["pipx","run","--spec","pkg==1.2.3","cmd"]"#,
        r#"["pipx","run","--python","3.12","--no-cache","-v","--verbose","-q","--quiet","--system-site-packages","pkg==1.2.3"]"#,
        r#"["docker","run","-i","--rm","-e","GITHUB_PERSONAL_ACCESS_TOKEN","ghcr.io/github/github-mcp-server:v2.2.0"]"#,
        r#"["docker","run","--interactive","--rm","--env=A=b","host:5000/team/img:1.2"]"#,
        r#"["podman","run","-i","--rm","img@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]"#,
        r#"["podman","run","-i","--rm","--init","--read-only","-q","--privileged","--no-healthcheck","img:latest@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"]"#,
        r#"["github-mcp-server","stdio","--read-only","--toolsets","issues"]"#,
        r#"["/opt/node","server.js"]"#,
        r#"["python3","server.py"]"#,
        r#"["python3","-m","my_server"]"#,
        r#"["python3","server.py","-m","uv"]"#,
        r#"["python3","-u"]"#,
        r#"["python3","-m"]"#,
        r#"["python3","-u","-X","dev","server.py"]"#,
        r#"["nerdctl","run","-i","--rm","img:1.2"]"#,
        r#"["/usr/local/bin/finch","run","-i","--rm","img@sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"]"#,
        r#"["go","run","github.com/example/server@v1.2.3","--user=someone@example.com"]"#,
        r#"["go","run","-mod=mod","example.com/x/server@v0.4.0-rc.1"]"#,
        r#"["go","run","/srv/server/main.go"]"#,
        r#"["go","tool","example-server"]"#,
    ] {
        assert_eq!(problem(argv), None, "{argv}");
    }
}

#[test]
fn every_form_that_is_refused() {
    for (argv, expected) in [
        (
            r#"["npx","server"]"#,
            r#"npx runs server without an exact version; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (
            r#"["NPX","server"]"#,
            r#"npx runs server without an exact version; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (
            r#"["/opt/bin/Uvx","server"]"#,
            r#"uvx runs server without an exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["npx","-y","server@latest"]"#,
            r#"npx runs server@latest without an exact version; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (
            r#"["npx","server@^1.2.3"]"#,
            r#"npx runs server@^1.2.3 without an exact version; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (
            r#"["npx","github:user/repo"]"#,
            r#"npx runs github:user/repo without an exact version; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (
            r#"["npx","-p","server","cmd"]"#,
            r#"npx -p server has no exact version; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (
            r#"["npx","-y"]"#,
            r#"npx names nothing to run; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (r#"["npx","-p"]"#, r#"npx -p needs a value"#),
        (r#"["npx","-c","evil"]"#, r#"npx -c runs a shell command"#),
        (r#"["npx","--call=evil"]"#, r#"npx --call runs a shell command"#),
        (
            r#"["npx","--registry","x","a@1.0.0"]"#,
            r#"ksproxy does not know the option --registry of npx; it reads every option so that nothing unpinned runs"#,
        ),
        (
            r#"["npx","--yes=true","a@1.0.0"]"#,
            r#"ksproxy does not know the option --yes=true of npx; it reads every option so that nothing unpinned runs"#,
        ),
        (
            r#"["bunx","server@1"]"#,
            r#"bunx runs server@1 without an exact version; write the package as name@1.2.3 or @scope/name@1.2.3"#,
        ),
        (
            r#"["uvx","mcp-atlassian"]"#,
            r#"uvx runs mcp-atlassian without an exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","pkg@latest"]"#,
            r#"uvx runs pkg@latest without an exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","pkg==1.2.3"]"#,
            r#"uvx runs pkg==1.2.3 without an exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","--from","pkg==1.2.*","cmd"]"#,
            r#"uvx --from pkg==1.2.* has no exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","--from","git+https://example.com/x.git","cmd"]"#,
            r#"uvx --from git+https://example.com/x.git has no exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","--from","./local","cmd"]"#,
            r#"uvx --from ./local has no exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","--from","pkg>=1.0","cmd"]"#,
            r#"uvx --from pkg>=1.0 has no exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","--with","dep","pkg@1.0"]"#,
            r#"uvx --with dep has no exact version; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["uvx","--with-requirements","r.txt","pkg@1.0"]"#,
            r#"uvx --with-requirements reads its packages from a file, which ksproxy cannot check"#,
        ),
        (
            r#"["uvx","--with-editable",".","pkg@1.0"]"#,
            r#"uvx --with-editable runs a package from a folder, which ksproxy cannot check"#,
        ),
        (
            r#"["uvx","--index-url","https://example.com","pkg@1.0"]"#,
            r#"ksproxy does not know the option --index-url of uvx; it reads every option so that nothing unpinned runs"#,
        ),
        (
            r#"["uvx","--from","pkg==1.0"]"#,
            r#"uvx names nothing to run; write name@1.2.3, or --from 'name==1.2.3' and the command"#,
        ),
        (
            r#"["pipx","install","pkg==1.0"]"#,
            r#"pipx is accepted only as pipx run; write --spec name==1.2.3 and the command, or name==1.2.3"#,
        ),
        (
            r#"["pipx","run","pkg"]"#,
            r#"pipx run runs pkg without an exact version; write --spec name==1.2.3 and the command, or name==1.2.3"#,
        ),
        (
            r#"["pipx","run","--spec","pkg","cmd"]"#,
            r#"pipx run --spec pkg has no exact version; write --spec name==1.2.3 and the command, or name==1.2.3"#,
        ),
        (
            r#"["pipx","run","--pip-args=--pre","pkg==1.0"]"#,
            r#"pipx run --pip-args passes options to pip, which ksproxy cannot check"#,
        ),
        (
            r#"["pipx","run"]"#,
            r#"pipx run names nothing to run; write --spec name==1.2.3 and the command, or name==1.2.3"#,
        ),
        (
            r#"["docker","pull","img:1"]"#,
            r#"docker is accepted only as docker run -i --rm IMAGE:TAG"#,
        ),
        (
            r#"["docker","run","--rm","img:1"]"#,
            r#"docker run needs -i, so that the server reads its messages"#,
        ),
        (
            r#"["docker","run","-i","img:1"]"#,
            r#"docker run needs --rm, so that no container is left behind"#,
        ),
        (
            r#"["docker","run","-i","--rm"]"#,
            r#"docker run names no image; write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)"#,
        ),
        (
            r#"["docker","run","-i","--rm","img"]"#,
            r#"docker runs the image img without a fixed tag; write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)"#,
        ),
        (
            r#"["docker","run","-i","--rm","img:latest"]"#,
            r#"docker runs the image img:latest without a fixed tag; write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)"#,
        ),
        (
            r#"["docker","run","-i","--rm","host:5000/img"]"#,
            r#"docker runs the image host:5000/img without a fixed tag; write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)"#,
        ),
        (
            r#"["docker","run","-i","--rm","img:"]"#,
            r#"docker runs the image img: without a fixed tag; write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)"#,
        ),
        (
            r#"["docker","run","-i","--rm","img@sha256:abc"]"#,
            r#"docker runs the image img@sha256:abc without a fixed tag; write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)"#,
        ),
        (
            r#"["docker","run","-it","--rm","img:1"]"#,
            r#"ksproxy does not know the option -it of docker run; it reads every option so that nothing unpinned runs"#,
        ),
        (
            r#"["docker","run","-i","-t","--rm","img:1"]"#,
            r#"docker run -t gives the server a terminal, which breaks its messages"#,
        ),
        (
            r#"["podman","run","-i","--rm","--detach","img:1"]"#,
            r#"podman run --detach runs the server in the background, away from ksproxy"#,
        ),
        (r#"["podman","run","-i","--rm","-e"]"#, r#"podman run -e needs a value"#),
        (
            r#"["docker","--context","x","run","-i","--rm","img:1"]"#,
            r#"docker is accepted only as docker run -i --rm IMAGE:TAG"#,
        ),
        (
            r#"["npm","exec","pkg@1.0.0"]"#,
            r#"npm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["npm","--yes","x","pkg@1.0.0"]"#,
            r#"npm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["npm","--prefix","/x","exec","pkg"]"#,
            r#"npm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["npm","exe","pkg"]"#,
            r#"npm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["npm","create","pkg"]"#,
            r#"npm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["npm","init","pkg"]"#,
            r#"npm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["npm","start"]"#,
            r#"npm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["pnpm","--dir","/x","dlx","pkg"]"#,
            r#"pnpm is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["pnpx","pkg@1.0.0"]"#,
            r#"pnpx is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["yarn","--cwd","/x","dlx","pkg"]"#,
            r#"yarn is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["bun","x","pkg@1.0.0"]"#,
            r#"bun is not accepted: it can download and run a package that ksproxy cannot see pinned; use bunx with an exact version"#,
        ),
        (
            r#"["bun","/srv/mcp/server.ts"]"#,
            r#"bun is not accepted: it can download and run a package that ksproxy cannot see pinned; use bunx with an exact version"#,
        ),
        (
            r#"["/usr/bin/uv","tool","run","pkg@1.0"]"#,
            r#"uv is not accepted: it can download and run a package that ksproxy cannot see pinned; use uvx with an exact version, or python for a script of your own"#,
        ),
        (
            r#"["uv","--directory","/x","tool","run","pkg"]"#,
            r#"uv is not accepted: it can download and run a package that ksproxy cannot see pinned; use uvx with an exact version, or python for a script of your own"#,
        ),
        (
            r#"["uv","tool","uvx","pkg"]"#,
            r#"uv is not accepted: it can download and run a package that ksproxy cannot see pinned; use uvx with an exact version, or python for a script of your own"#,
        ),
        (
            r#"["uv","run","--with","pkg","pkg"]"#,
            r#"uv is not accepted: it can download and run a package that ksproxy cannot see pinned; use uvx with an exact version, or python for a script of your own"#,
        ),
        (
            r#"["deno","run","npm:pkg"]"#,
            r#"deno is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version, or node for a script of your own"#,
        ),
        (
            r#"["nerdctl","run","-i","--rm","img"]"#,
            r#"nerdctl runs the image img without a fixed tag; write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)"#,
        ),
        (
            r#"["finch","pull","img:1"]"#,
            r#"finch is accepted only as finch run -i --rm IMAGE:TAG"#,
        ),
        (
            r#"["dnx","some.tool"]"#,
            r#"dnx is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx, bunx, uvx or pipx run with an exact version, or a program you installed"#,
        ),
        (
            r#"["pixi","exec","pkg"]"#,
            r#"pixi is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx, bunx, uvx or pipx run with an exact version, or a program you installed"#,
        ),
        (
            r#"["mise","x","pkg"]"#,
            r#"mise is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx, bunx, uvx or pipx run with an exact version, or a program you installed"#,
        ),
        (
            r#"["corepack","pnpm","dlx","pkg"]"#,
            r#"corepack is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx, bunx, uvx or pipx run with an exact version, or a program you installed"#,
        ),
        (
            r#"["go","run","github.com/example/server@latest"]"#,
            r#"go run runs github.com/example/server@latest without an exact version; write the module as path@v1.2.3"#,
        ),
        (
            r#"["go","run","-mod=mod","example.com/x/server@v1"]"#,
            r#"go run runs example.com/x/server@v1 without an exact version; write the module as path@v1.2.3"#,
        ),
        (
            r#"["python3","-m","pipx","run","pkg"]"#,
            r#"python3 -m pipx is not accepted: it can download and run a package that ksproxy cannot see pinned; use pipx run with an exact version"#,
        ),
        (
            r#"["/usr/bin/python3.12","-m","uv","tool","run","pkg"]"#,
            r#"python3.12 -m uv is not accepted: it can download and run a package that ksproxy cannot see pinned; use uvx with an exact version"#,
        ),
        (
            r#"["python3","-W","ignore","-X","dev","-m","uv","x"]"#,
            r#"python3 -m uv is not accepted: it can download and run a package that ksproxy cannot see pinned; use uvx with an exact version"#,
        ),
        (
            r#"["Python","-mpipx","run","pkg"]"#,
            r#"Python -m pipx is not accepted: it can download and run a package that ksproxy cannot see pinned; use pipx run with an exact version"#,
        ),
        (
            r#"["NPM","exec","pkg"]"#,
            r#"NPM is not accepted: it can download and run a package that ksproxy cannot see pinned; use npx with an exact version"#,
        ),
        (
            r#"["/opt/bin/Uv","tool","run","pkg"]"#,
            r#"Uv is not accepted: it can download and run a package that ksproxy cannot see pinned; use uvx with an exact version, or python for a script of your own"#,
        ),
    ] {
        assert_eq!(problem(argv).as_deref(), Some(expected), "{argv}");
    }
}

// Each rule of a version and of a digest, one step past what it takes.
#[test]
fn what_is_one_step_past_a_pin_is_refused() {
    let hint = "write the package as name@1.2.3 or @scope/name@1.2.3";
    assert_eq!(
        problem(r#"["npx","-p","a@1.2.3","-p","b","x"]"#),
        Some(format!("npx -p b has no exact version; {hint}"))
    );
    let four = format!("npx runs a@1.2.3.4 without an exact version; {hint}");
    assert_eq!(problem(r#"["npx","a@1.2.3.4"]"#), Some(four));
    let image = |digits: usize| {
        problem(&format!(
            r#"["docker","run","-i","--rm","img@sha256:{}"]"#,
            "a".repeat(digits)
        ))
    };
    assert_eq!(image(64), None);
    assert!(image(65).is_some_and(|why| why.contains("without a fixed tag")));
    assert!(image(63).is_some());
}
