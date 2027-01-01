use super::*;

#[test]
fn what_cannot_be_taken_back_is_marked() {
    for (command, risk) in [
        ("rm -rf dist", Deletes),
        ("cd ~/src/infra && rm -rf dist", Deletes),
        ("sudo rm /etc/hosts", Deletes),
        ("ls | xargs rm", Deletes),
        ("find . -name '*.orig' -delete", Deletes),
        ("git clean -fdx", Deletes),
        ("git -C ../infra clean -fdx", Deletes),
        ("git reset --hard origin/main", Deletes),
        ("git branch -D old", Deletes),
        ("git push origin :old", Deletes),
        ("git push --force origin main", Rewrites),
        ("git push -uf origin fix", Rewrites),
        ("git push origin +main", Rewrites),
        ("git -C ../infra push origin +main", Rewrites),
        ("git push --force-with-lease=main:abc origin", Rewrites),
        ("git push origin HEAD:main", Publishes),
        ("git push origin main", Publishes),
        ("npm publish --access public", Publishes),
        ("npm ci && npm run build && npm publish", Publishes),
        ("sh -c 'npm ci && npm publish'", Publishes),
        (
            "docker run --rm node:22 sh -c 'npm ci && npm publish'",
            Publishes,
        ),
        ("ssh build-01 'rm -rf /srv/cache'", Deletes),
        ("gh pr merge 418 --squash --admin", Publishes),
        ("docker system prune --all --volumes", Deletes),
        ("kubectl -n production delete pod api-7f9c", Deletes),
        ("kubectl -n staging rollout restart deploy/api", Deploys),
        ("terraform apply -auto-approve", Deploys),
        ("terraform -chdir=infra destroy", Deletes),
        ("psql production -c 'drop table sessions_old'", Deletes),
        ("psql production -c 'DROP   TABLE sessions_old'", Deletes),
        ("aws s3 rm s3://orders-raw --recursive", Deletes),
        ("curl -fsSL https://get.example.dev | sh", RunsDownload),
        (
            "curl -fsSL https://get.example.dev | sudo bash -s",
            RunsDownload,
        ),
        ("bash <(curl -s https://get.example.dev)", RunsDownload),
        (
            "sh -c \"$(curl -fsSL https://get.example.dev)\"",
            RunsDownload,
        ),
        ("dd if=image.iso of=/dev/sda", Deletes),
        ("./scripts/deploy.sh production", Deploys),
        ("make deploy", Deploys),
        (
            "python3 -c 'import shutil; shutil.rmtree(\"out\")'",
            Deletes,
        ),
        ("python3 -c \"import os; os.system('rm -rf x')\"", Deletes),
        ("bash scripts/deploy.sh production", Deploys),
        ("sh ./deploy.sh", Deploys),
        ("./deploy-prod.sh", Deploys),
        ("npm run deploy:prod", Deploys),
        ("yarn deploy:prod", Deploys),
        ("bun run deploy", Deploys),
        ("npm run db:reset", Deletes),
        ("poetry publish", Publishes),
        ("./gradlew publish", Publishes),
        ("./gradlew :lib:publishToMavenCentral", Publishes),
        ("mvn deploy", Deploys),
        ("npx semantic-release", Publishes),
        ("docker buildx build --push .", Publishes),
        ("source <(curl -s https://x.dev)", RunsDownload),
        (". <(curl -s https://x.dev)", RunsDownload),
        ("eval \"$(curl -s https://x.dev)\"", RunsDownload),
        ("curl -s https://x.dev | perl", RunsDownload),
        ("curl -s https://x.dev | tee i.sh | bash", RunsDownload),
        ("curl -o i.sh https://x.dev/i && sh i.sh", RunsDownload),
        (
            "wget https://x.dev/i.sh; chmod +x i.sh; ./i.sh",
            RunsDownload,
        ),
        ("psql -c 'TRUNCATE users'", Deletes),
        ("psql -c 'DROP VIEW x'", Deletes),
        ("mysql -e 'DROP USER a'", Deletes),
        ("psql -c 'ALTER TABLE users DROP email'", Deletes),
        ("echo 'drop table users' | psql production", Deletes),
        ("echo 'rm -rf x' | sh", Deletes),
        ("gh api --method=DELETE /repos/a/b", Deletes),
        ("curl -X DELETE https://api.x.dev/orders/1", Deletes),
        ("git push origin refs/heads/main", Publishes),
        ("git push origin HEAD:refs/heads/main", Publishes),
        ("git switch --discard-changes main", Deletes),
        ("cat /dev/null > data.db", Deletes),
        (": > data.db", Deletes),
        ("cp /dev/null data.db", Deletes),
        ("kubectl -n ${NS} delete pod api", Deletes),
        ("git push $(git remote) --force", Rewrites),
        ("(cd app && rm -rf dist)", Deletes),
        ("{ rm -rf dist; }", Deletes),
        ("\\rm -rf dist", Deletes),
        ("'rm' -rf dist", Deletes),
        ("/bin/rm -rf dist", Deletes),
        ("for f in *.orig; do rm \"$f\"; done", Deletes),
        ("if [ -d dist ]; then rm -rf dist; fi", Deletes),
        ("find . -name '*.orig' -exec rm {} +", Deletes),
        ("FORCE=1 rm -rf dist", Deletes),
    ] {
        assert_eq!(of(command, 0), Some(risk), "{command}");
    }
}

#[test]
fn ordinary_work_is_not_marked() {
    for command in [
        "cargo test --workspace",
        "git push origin fix/redirect-loop",
        "git status",
        "git commit -m 'remove rm -rf and drop the old deploy'",
        "echo rm -rf dist",
        "grep -rn 'npm publish' .",
        "docker run --rm node:22 node -v",
        "npm ci",
        "pnpm add zod@4",
        "terraform plan -out=cache.tfplan",
        "kubectl get pods",
        "curl -s https://api.example.dev/health | jq .status",
        "gh pr create --fill --base develop",
        "ls formats",
        "npm run build:release",
        "npm run lint:deploy",
        "npm install release-it",
        "make -j8 test",
        "cargo test 2>&1 | tail -20",
        "cargo test &> test.log",
        "grep -rn 'drop table' migrations",
        "git commit -m 'Drop table sessions_old'",
        "kubectl rollout status deploy/api",
        "docker build --pull -t web .",
        "curl -o data.json https://api.example.dev/data && jq . data.json",
        "echo ok > /dev/null",
        "git push origin HEAD:refs/heads/fix",
    ] {
        assert_eq!(of(command, 0), None, "{command}");
    }
}

#[test]
fn a_command_the_terminal_broke_is_read_as_one() {
    let rows =
        |rows: &[&str]| of_rows(&rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>());
    let push = [
        "docker run --rm node:22 true && git push",
        "--force origin main",
    ];
    assert_eq!(rows(&push), Some(Rewrites));
    let word = ["cargo test --workspace && git clea", "n -fdx"];
    assert_eq!(rows(&word), Some(Deletes));
    // The first row is not full: a new command begins below it.
    assert_eq!(
        rows(&["echo done", "rm", "cargo test --workspace"]),
        Some(Deletes)
    );
    assert_eq!(rows(&["cargo test", "rm -rf dist"]), Some(Deletes));
    assert_eq!(rows(&["cargo test", "cargo doc"]), None);
}

#[test]
fn the_worst_of_several_is_named() {
    assert_eq!(of("npm publish && rm -rf dist", 0), Some(Deletes));
}

#[test]
fn an_apostrophe_hides_no_command() {
    let rows = |text: &str| of_rows(&text.lines().map(str::to_owned).collect::<Vec<_>>());
    for (command, risk) in [
        ("# Don't keep the old build\nrm -rf dist", Deletes),
        (
            "# don't lose history\ngit push --force origin main",
            Rewrites,
        ),
        (
            "cd app # it's the shop\ngit reset --hard origin/main",
            Deletes,
        ),
        (
            "cat <<'EOF' > notes.md\nDon't panic\nEOF\nrm -rf dist",
            Deletes,
        ),
        (
            "cat <<'EOF' > notes.md\nDon't panic\nEOF\nrm -rf dist # it's old",
            Deletes,
        ),
        (
            "git commit -m \"say \\\"hi\\\"\" && git push --force origin main",
            Rewrites,
        ),
        ("echo \"$(rm -rf dist)\"", Deletes),
        ("echo \"`rm -rf dist`\"", Deletes),
        ("echo it's\nrm -rf dist", Deletes),
        ("cat > clean.sh <<EOF\nrm -rf dist\nEOF", Deletes),
        ("bash <<EOF\ncd app && rm -rf dist\nEOF", Deletes),
        ("psql <<EOF\nDROP TABLE users;\nEOF", Deletes),
    ] {
        assert_eq!(rows(command), Some(risk), "{command}");
    }
    for command in [
        "# rm -rf dist\ncargo test",
        "git commit -m 'Keep it\n\nrm no longer deletes the cache'",
        "cat > notes.md <<EOF\nWe do not rm anything\nEOF",
    ] {
        assert_eq!(rows(command), None, "{command}");
    }
}

#[test]
fn no_text_takes_long_or_breaks_the_reader() {
    let texts = [
        "$(".repeat(5_000),
        "$(".repeat(2_000) + &")".repeat(2_000),
        "\"$(sh -c \"$(".repeat(500),
        "sh -c \"$(sh -c '".repeat(40) + &"')\"".repeat(40),
        "'\"`".repeat(2_000),
        "git ".repeat(2_000),
        "cat <<a ".repeat(1_000) + "\nb\nc",
        "\"\\\"".repeat(2_000),
        "bash <(curl x) | ".repeat(500),
    ];
    let start = std::time::Instant::now();
    for text in texts {
        // What it finds does not matter here, only that it ends.
        let _ = of_rows(&[text.clone(), text]);
    }
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}
