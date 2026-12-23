# Code signing with SignPath

Status: **prepared, not active.** The [SignPath Foundation](https://signpath.org/) signs open source projects free of charge. The certificate is issued to SignPath Foundation, so Windows shows that name as the publisher, not the name of the developer.

A signature shows who built a file and that it was not changed. SmartScreen can still warn about new files until they are known.

## Before applying

- [ ] The [conditions](https://signpath.org/terms) are read and accepted. Among them: an OSI license without proprietary parts, a maintained and already released project, and the right of SignPath to refuse a project or revoke its certificate.
- [ ] Two-factor authentication is on for GitHub and will be on for SignPath, for everybody in the project.
- [ ] The workflow [release.yml](../.github/workflows/release.yml) is on `main` and has built a release. SignPath signs only files that were built from this repository on GitHub's own runners.
- [ ] The code signing policy below is in both READMEs. SignPath asks for it on the front page of the project.

## Setting it up after approval

1. In SignPath, link the trusted build system **GitHub.com** to the project and install the SignPath GitHub App for this repository.
2. Create the project with the slug `rustremote` and enter [signpath-artifact-configuration.xml](../packaging/signing/signpath-artifact-configuration.xml) as its artifact configuration.
3. Use the signing policy `release-signing`, with approval by hand for every request. Try a `test-signing` policy first: the path of the program inside the MSI in the configuration has not been checked by SignPath yet.
4. Create an API token for a user who may only submit requests.
5. In the GitHub repository, under Settings > Secrets and variables > Actions:

   | Kind | Name | Value |
   |---|---|---|
   | Secret | `SIGNPATH_API_TOKEN` | the token of step 4 |
   | Variable | `SIGNPATH_ORGANIZATION_ID` | the organization ID; this switches signing on |
   | Variable, optional | `SIGNPATH_PROJECT_SLUG` | if it is not `rustremote` |
   | Variable, optional | `SIGNPATH_POLICY_SLUG` | if it is not `release-signing`, e.g. `test-signing` for a trial |

From then on the workflow waits up to five hours for the approval in SignPath and puts only signed packages on the draft release. If signing fails, no draft is created. Try it with a version tag; a run started by hand does not sign.

After the first signed release, change the parts of both READMEs that say the packages are not signed.

## What is signed

Both MSI files and `rustremote.exe` inside them, the NSIS setup file, and `rustremote.exe` in the portable zip. SignPath cannot open NSIS installers, so the program that the setup file installs stays unsigned. The MSIX is signed by the Microsoft Store.

## Text for the READMEs

> ### Code signing policy
>
> Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).
>
> - Committer, reviewer and approver: [ahmtozdmr](https://github.com/ahmtozdmr)
> - Privacy: see the [privacy policy](PRIVACY.md).
