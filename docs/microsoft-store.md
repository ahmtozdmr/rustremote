# Microsoft Store updates

When a GitHub release is published, [store.yml](../.github/workflows/store.yml) takes the MSIX of the same release run, uploads it to Partner Center and sets the text "What's new in this version". Microsoft still certifies every update, so it appears in the Store hours or days later.

It is off until the setup below is done.

## Setup (once)

1. **Connect a Microsoft Entra tenant.** Partner Center > Account settings > Organization profile > Tenants. Connect one, or create a new one there.
2. **Create the application.** Partner Center > Account settings > User management > Microsoft Entra applications > Add > Create. Give it the role **Manager (Windows)**. Open it afterwards, press **Add new key** and copy the key at once; it is shown only one time.
3. **Save four secrets.** GitHub > Settings > Secrets and variables > Actions > Secrets:

   | Secret | Value |
   | --- | --- |
   | `AZURE_AD_TENANT_ID` | Tenant ID, from the Tenants page |
   | `AZURE_AD_APPLICATION_CLIENT_ID` | Client ID of the application |
   | `AZURE_AD_APPLICATION_SECRET` | The key from step 2 |
   | `SELLER_ID` | Seller ID, Partner Center > Account settings > Identifiers |

4. **Switch it on.** On the tab **Variables** of the same page add `MSSTORE_MODE`:
   - `draft`: the package and the text are uploaded, and you press **Submit for certification** in Partner Center. Start with this.
   - `submit`: it is also handed in for certification.

   Without the variable nothing is sent.

The key can change the Store page of the app. Do not write it anywhere else. It expires; then create a new one and replace the secret.

## For each version

Write the text for the Store in [whats-new.md](../packaging/msix/whats-new.md), with one part for each language of the Store listing. The rest happens when the release is published.

## Sending by hand

Actions > Microsoft Store > Run workflow, with the tag of the release. This works without `MSSTORE_MODE`, and as long as GitHub keeps the package of the release run (90 days by default).

## When it stops

- **"a submission is already on its way"**: Microsoft is still certifying the last one. Run it by hand when that is finished.
- **"Partner Center has an unfinished submission"**: finish or delete it there, or run by hand with "Discard an unfinished submission".
- **"The sign-in failed"**: usually the key has expired.
