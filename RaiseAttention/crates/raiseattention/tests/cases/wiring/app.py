"""an app wired up from settings, the way a server's start-up would. what fastapi raises
as it's wired is misuse, told only at pedantic, but a route's address still isn't sure"""

# ra: strict

from fastapi import APIRouter, Depends, FastAPI


def signed_in() -> bool:
    return True


def make_app(prefix: str, title: str) -> FastAPI:
    router = APIRouter(prefix=prefix, tags=["the site"])
    app = FastAPI(title=title, openapi_url=prefix + "/openapi.json")
    app.include_router(router, prefix=prefix, dependencies=[Depends(signed_in)])
    app.add_middleware(object)
    return app


def address(app: FastAPI, name: str, slug: str) -> str:
    return str(app.url_path_for(name, slug=slug))
