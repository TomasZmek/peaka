"""Vymyšlená USDA FoodData Central pro lokální vývoj (#348): `uvicorn mock_usda:app --port 8002`, pak
USDA_URL=http://127.0.0.1:8002 a libovolný USDA_API_KEY (aspoň 8 znaků). Potraviny i hodnoty jsou smyšlené."""
from fastapi import Body, FastAPI, Header, HTTPException

app = FastAPI()


def n(nid: int, num: str, unit: str, value: float) -> dict:
    return {"nutrientId": nid, "nutrientNumber": num, "unitName": unit, "value": value}


FOODS = [
    {"fdcId": 9000001, "description": "Oats, rolled, dry", "dataType": "SR Legacy",
     "foodNutrients": [n(1008, "208", "KCAL", 380), n(1003, "203", "G", 13.5), n(1005, "205", "G", 68), n(1079, "291", "G", 10),
                       n(2000, "269", "G", 1), n(1004, "204", "G", 6.5), n(1258, "606", "G", 1.2), n(1093, "307", "MG", 6)],
     "foodMeasures": [{"disseminationText": "1 cup", "gramWeight": 80}, {"disseminationText": "1 tbsp", "gramWeight": 5}]},
    {"fdcId": 9000002, "description": "Chicken breast, roasted", "dataType": "Foundation",
     "foodNutrients": [n(2047, "957", "KCAL", 160), n(1003, "203", "G", 31), n(1004, "204", "G", 3.5), n(1258, "606", "G", 1), n(1093, "307", "MG", 70)],
     "foodMeasures": []},
    {"fdcId": 9000003, "description": "Beef goulash with dumplings", "dataType": "Survey (FNDDS)",
     "foodNutrients": [n(1008, "208", "KCAL", 165), n(1003, "203", "G", 9), n(1005, "205", "G", 17), n(1079, "291", "G", 1.2),
                       n(2000, "269", "G", 2), n(1004, "204", "G", 6.5), n(1093, "307", "MG", 380)],
     "foodMeasures": [{"disseminationText": "1 cup", "gramWeight": 245}, {"disseminationText": "Quantity not specified", "gramWeight": 350}]},
    {"fdcId": 9000004, "description": "Egg, whole, raw", "dataType": "SR Legacy",
     "foodNutrients": [n(1008, "208", "KCAL", 143), n(1003, "203", "G", 12.6), n(1005, "205", "G", 0.7), n(1004, "204", "G", 9.5),
                       n(1258, "606", "G", 3.1), n(1093, "307", "MG", 142)],
     "foodMeasures": [{"disseminationText": "1 large", "gramWeight": 50}]},
]


@app.post("/v1/foods/search")
def search(body: dict = Body(...), x_api_key: str = Header(default="")):
    if len(x_api_key) < 8:
        raise HTTPException(403, "API_KEY_INVALID")
    words = str(body.get("query", "")).lower().split()
    types = body.get("dataType") or []
    hits = [f for f in FOODS if all(w in f["description"].lower() for w in words) and (not types or f["dataType"] in types)]
    size = int(body.get("pageSize", 50))
    return {"totalHits": len(hits), "currentPage": 1, "totalPages": 1, "foods": hits[:size]}
