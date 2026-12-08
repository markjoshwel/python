"""exceptions a framework is told to catch may get out of anything"""

from fastapi import FastAPI, HTTPException

app = FastAPI()


class Refusal(Exception):
    pass


class Unhandled(Exception):
    pass


@app.exception_handler(Refusal)
def refused(request, error):
    return {"refused": str(error)}


@app.get("/things/{name}")
def thing(name: str) -> dict:
    if name == "secret":
        raise Refusal(name)
    if name == "missing":
        raise HTTPException(404)
    if name == "broken":
        raise Unhandled(name)

    return {"name": name}
