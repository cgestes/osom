# osom.ooo

Osom's website: a homepage, the privacy policy (`/privacy`) and the terms of service (`/tos`). Google's and Microsoft's sign-in screens link to these pages, from **Branding** in Google Auth Platform and **Branding & properties** in Microsoft Entra.

The pages are in `public/`: plain HTML and one stylesheet, with no build step. Each page is a folder's `index.html`. The colours are `margin-ui`'s ([theme.css](../crates/margin-ui/assets/theme.css)), and `icon.svg` and `apple-touch-icon.png` are copies of `osom-web`'s icons.

The privacy policy states what Osom does with each Google and Microsoft permission and where the data goes. When the permissions a space asks for change (`crates/osom-integrations`), or what the agent's tools do with them (`crates/osom-server/src/integrations/tools/`), update `public/privacy/index.html` and its date in the same commit.

Preview it as Cloudflare serves it, at `http://localhost:8787`:

```sh
cd site && npx wrangler dev
```

## Publish

Cloudflare serves `public/` as a Worker with static assets only ([`wrangler.jsonc`](wrangler.jsonc)). `/privacy` and `/tos` are served as they are, and `/privacy/` redirects to `/privacy`. Cloudflare deploys the site on each push to `main` that changes `site/`.

To set it up, once:

1. In the Cloudflare dashboard, add the domain `osom.ooo` on the Free plan, then note the two nameservers it gives. It copies OVH's DNS records: under **DNS → Records** in Cloudflare (OVH's zone is no longer used), delete every record named `osom.ooo` or `www` except the `MX` and SPF `TXT` records, since Cloudflare attaches the site only to a name with no records.
2. At OVH, open **Web Cloud → Domain names → osom.ooo**. If DNSSEC is on, turn it off first. Under **DNS servers**, choose **Modify DNS servers** and replace OVH's with Cloudflare's two. Cloudflare emails you when the domain is active, from minutes to a day later.
3. In Cloudflare, under **Workers & Pages**, create an application by importing the GitHub repository `cgestes/osom`. Set its root directory (path) to `site`, leave the build command empty, and keep the deploy command `npx wrangler deploy`. In the Worker's build settings, set the build watch paths to `site/*` and turn off builds for branches other than `main`.
4. The first deploy attaches `osom.ooo` and `www.osom.ooo`, from `routes` in `wrangler.jsonc`, with their DNS records and certificates. It fails while the domain is not active yet, or while a name still has a record: retry it once it is.

To deploy by hand instead, run `npx wrangler login`, then `npx wrangler deploy` in `site/`.

The pages give `contact@osom.ooo` as the address to write to. Cloudflare's **Email Routing** forwards it to your own mailbox.
