"""Exemplo de conexao do Playwright ao Vix via CDP mantendo sessao persistente."""

from playwright.sync_api import sync_playwright

VIX_CDP_URL = "http://127.0.0.1:9222"


def main() -> None:
    with sync_playwright() as p:
        browser = p.chromium.connect_over_cdp(VIX_CDP_URL)
        context = browser.contexts[0] if browser.contexts else browser.new_context()
        context.add_cookies(
            [
                {
                    "name": "sid",
                    "value": "sessao-playwright",
                    "domain": "exemplo.com",
                    "path": "/",
                    "expires": 4102444800,
                    "httpOnly": True,
                    "secure": True,
                    "sameSite": "Lax",
                }
            ]
        )
        print("Cookies salvos no perfil:", context.cookies())
        browser.close()


if __name__ == "__main__":
    main()
