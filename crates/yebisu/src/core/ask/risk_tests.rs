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
    ] {
        assert_eq!(of(command), Some(risk), "{command}");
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
    ] {
        assert_eq!(of(command), None, "{command}");
    }
}

#[test]
fn a_command_the_terminal_broke_is_read_as_one() {
    let rows =
        |rows: &[&str]| of_rows(&rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>());
    assert_eq!(rows(&["git push", "--force origin main"]), Some(Rewrites));
    assert_eq!(rows(&["cargo test", "rm -rf dist"]), Some(Deletes));
    assert_eq!(rows(&["cargo test", "cargo doc"]), None);
}

#[test]
fn the_worst_of_several_is_named() {
    assert_eq!(of("npm publish && rm -rf dist"), Some(Deletes));
}
