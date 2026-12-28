# How to release

For the owner of the repository. Nothing becomes public before step 4.

## Once, before the first release
1. Make the repository public.
2. **PyPI:** make an account. Under *Publishing*, add a *pending publisher* for GitHub: project `glasspack`, owner `leo2006-206`, repository `glasspack`, workflow `release.yml`, environment `pypi`. This does not reserve the name.
3. **crates.io:** log in with GitHub, confirm your e-mail address, and make a token. The first version has to be published by hand (step 5).

## Each release
1. Set the new version in `Cargo.toml`, run `cargo build` so that `Cargo.lock` follows, and write what is new into `CHANGELOG.md` under `## VERSION`. Commit and push.
2. Tag it, with the same version:
   ```bash
   git tag v0.1.0 && git push origin v0.1.0
   ```
3. GitHub runs all tests on Linux, macOS and Windows, and makes a **draft** under *Releases* from the files that passed. Look at it, download it, try it. That can take an hour or more, for there are few Macs. If a job was cancelled because it got no machine, press **Re-run failed jobs**.
4. Press **Publish release**. This also sends the four wheels to PyPI. **It cannot be taken back:** a version number can never be used twice there.
5. **crates.io, first version only:** `cargo login`, then `cargo publish`. After that, on crates.io under *Settings, Trusted Publishing* add this repository with workflow `release.yml` and environment `crates`, and in the GitHub repository set the variable `CRATES_IO` to `yes`. From then on step 4 does it.
