# axon admin and identity references

Open [index.html](index.html) directly in a browser. Keep this folder together. All fonts, icons, styles, and scripts are local. The preview uses fictional data in memory. Reload to reset it. Use sample passwords only.

[Dark desktop](dark.png) · [Light desktop](light.png) · [Mobile](mobile.png)

## Walkthrough

- Home pairs pending requests with workspace membership. Review requests and approve either user. Return Home to see the count, distribution, and activity change. Approve both to see the empty queue.
- Users and Audit show the full sample lists. Tokens and Teams show compact inventory layouts. Stored tokens stay masked.
- Choose Zitadel in Your account or sign out to see sign-in. The links below the form open registration, password change, password reset, local key, and email verification views. These screens simulate navigation only. They never submit credentials.
- Use the theme switcher in the upper-right corner of every page to choose system, light, or dark mode. Below 960 px the sidebar becomes a rail. At 800 px the page stacks, and at 640 px navigation moves above the content.

## Implementation notes

The Home and internal views are design references. A live client should derive counts and permissions from the server and restrict the queue, membership totals, and audit events to administrators. The email example illustrates a verification code message and is not an installed mail template.

The local token stylesheet, variable fonts, and logo artwork are snapshots of the axon design system. Lucide icons are included under LUCIDE-LICENSE. The password script mirrors the development login proxy script. Refresh both copies together.

For the bundled Zitadel Login v4.22.1, the proxy serves the script on the login origin. It attaches a separate button to each password field, including fields added after navigation. Recheck label structure, keyboard operation, and each field after login image upgrades. An existing development stack needs the updated proxy mount on its next compose up. External identity providers manage their own login pages.

