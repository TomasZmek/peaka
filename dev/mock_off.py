"""Vymyšlená Open Food Facts pro lokální vývoj (#346): `uvicorn mock_off:app --port 8001`, pak
OFF_URL=http://127.0.0.1:8001. Výrobky i čárové kódy jsou smyšlené (prefix 400 = interní čísla)."""
from fastapi import FastAPI, HTTPException, Query

app = FastAPI()

PRODUCTS = [
    {"code": "4000000000013", "product_name_cs": "Jogurt bílý 3 %", "product_name": "Natural yogurt", "brands": "Ukázková mlékárna",
     "quantity": "150 g", "product_quantity": 150, "serving_size": "150 g", "serving_quantity": 150,
     "nutriments": {"energy-kcal_100g": 66, "proteins_100g": 4.5, "carbohydrates_100g": 5.2, "sugars_100g": 5.2, "fat_100g": 3, "saturated-fat_100g": 2, "salt_100g": 0.12}},
    {"code": "4000000000020", "product_name_cs": "Ovesné vločky jemné", "brands": "Ukázka",
     "quantity": "500 g", "product_quantity": "500", "serving_size": "40 g", "serving_quantity": 40,
     "nutriments": {"energy-kj_100g": 1556, "proteins_100g": 13, "carbohydrates_100g": 58.7, "sugars_100g": 1.1, "fat_100g": 7, "saturated-fat_100g": 1.3, "fiber_100g": 10, "salt_100g": 0.01}},
    {"code": "4000000000037", "product_name": "Tvaroh polotučný", "brands": "Ukázková mlékárna, Jiná",
     "quantity": "250 g", "nutriments": {"energy-kcal_100g": "118", "proteins_100g": "12,5", "carbohydrates_100g": 3.9, "sugars_100g": 3.9, "fat_100g": 5.5, "sodium_100g": 0.04}},
    {"code": "4000000000044", "product_name_cs": "Müsli s ovocem", "brands": "Ukázka",
     "quantity": "0,75 kg", "nutriments": {"energy-kcal_100g": 372, "proteins_100g": 9, "carbohydrates_100g": 63, "sugars_100g": 21, "fat_100g": 7.5, "saturated-fat_100g": 1.8, "fiber_100g": 8, "salt_100g": 0.05}},
    {"code": "4000000000051", "product_name": "Bez hodnot"},
]


def fold(s: str) -> str:
    return s.lower().translate(str.maketrans("áčďéěíňóřšťúůýž", "acdeeinorstuuyz"))


@app.get("/api/v2/product/{code}")
def product(code: str):
    for p in PRODUCTS:
        if p["code"] == code:
            return {"code": code, "status": 1, "status_verbose": "product found", "product": p}
    raise HTTPException(404, {"code": code, "status": 0, "status_verbose": "product not found"})


@app.get("/cgi/search.pl")
def search(search_terms: str = Query(""), page_size: int = 20):
    words = fold(search_terms).split()
    hits = [p for p in PRODUCTS if all(w in fold(" ".join(str(p.get(k, "")) for k in ("product_name", "product_name_cs", "brands"))) for w in words)]
    return {"count": len(hits), "page": 1, "page_size": page_size, "products": hits[:page_size]}


# Search-a-licious (#367): nové hledání podle názvu. Vrací jen kód, název a značku (jako skutečný index bez
# hodnot), takže Peaka hodnoty doplní z /api/v2/product. Použití: OFF_SEARCH_URL=http://127.0.0.1:8001
@app.get("/search")
def search_a_licious(q: str = Query(""), page_size: int = 20):
    words = fold(q).split()
    hits = [p for p in PRODUCTS if all(w in fold(" ".join(str(p.get(k, "")) for k in ("product_name", "product_name_cs", "brands"))) for w in words)]
    out = [{"code": p["code"], "product_name": {"main": p.get("product_name") or p.get("product_name_cs"), "cs": p.get("product_name_cs")},
            "brands": [b.strip() for b in p.get("brands", "").split(",") if b.strip()]} for p in hits[:page_size]]
    return {"hits": out, "count": len(hits), "page": 1, "page_size": page_size}
