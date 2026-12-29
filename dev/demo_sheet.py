"""Ukázková tabulka trenérky pro snímky obrazovky (#204): vymyšlený plán 8 týdnů zpět a 5 dopředu.

Tvar jako odpověď Google Sheets API values:batchGet (viz docs/sheet-format.md), sedí k aktivitám
z mocku v režimu MOCK_DEMO=1. Vypíše JSON na stdout:

    python3 dev/demo_sheet.py > /tmp/sheet.json
"""
import json
from datetime import date, timedelta

DAYS = ["Pondělí", "Úterý", "Středa", "Čtvrtek", "Pátek", "Sobota", "Neděle"]
PLAN = [
    "Volný běh 8-10km",
    "",
    "R2km, prot., ABC 5min, 2x rov., intervaly: 6x1km (@5:30) s p-2min, V2km",
    "Posilování 45min",
    "Střídavý běh 50min: 10min volně - 10min tempo (@5:25)",
    "",
    "Long run 16km",
]
MONTHS = ["Leden", "Únor", "Březen", "Duben", "Květen", "Červen", "Červenec", "Srpen", "Září", "Říjen",
          "Listopad", "Prosinec"]


def plan_sheets(today: date) -> list[dict]:
    monday = today - timedelta(days=today.weekday())
    sheets: dict[int, list] = {}
    for w in range(-8, 6):
        start = monday + timedelta(weeks=w)
        end = start + timedelta(days=6)
        year = end.year  # týden přes Nový rok patří do listu nového roku
        rows = sheets.setdefault(year, [["Datum", "Týden", "Den", "Trénink - plán", "Trénink - skutečnost",
                                         "Ostatní aktivity", "Počet km", "RPE (1-10)", "Komentář/Poznámka/Pocity"]])
        for i, day in enumerate(DAYS):
            text = PLAN[i]
            if w == 2 and i == 6:
                text = "Long run 20km"
            past = start + timedelta(days=i) < today
            rpe = {0: "4", 2: "7", 4: "6", 6: "5"}.get(i, "") if past else ""
            head = [f"{start.day}/{start.month} - {end.day}/{end.month}", str(w + 9)] if i == 0 else ["", ""]
            rows.append(head + [day, text, "", "", "", rpe, "v pohodě" if rpe == "4" else ""])
        rows.append(["", "", "Celkem km", "", "", "", "", "", ""])
    return [{"range": f"'Tréninkový plán {y}'!A1:M200", "values": v} for y, v in sorted(sheets.items())]


def sheet(today: date) -> dict:
    trip = today + timedelta(days=24)
    pay = []
    for k in range(4, 0, -1):
        m, y = today.month - k, today.year
        if m <= 0:
            m, y = m + 12, y - 1
        pay.append([str(y) if not pay or m == 1 else "", MONTHS[m - 1], "1 500 Kč", "", "800 Kč" if k % 2 else "", "1" if k % 2 else "",
                    "", "2 300 Kč" if k % 2 else "1 500 Kč", "✅"])
    pay.append(["", MONTHS[today.month - 1], "1 500 Kč", "", "", "", "900 Kč", "2 400 Kč", ""])
    return {
        "spreadsheetId": "ukazka",
        "valueRanges": plan_sheets(today) + [
            {"range": "'Dotazník klienta'!A1:N20", "values": [
                ["Jméno a příjmení", "(nečte se)", "", "PB", "čas", "tempo", "", "Tréninková tempa", ""],
                ["Zdravotní stav", "(nečte se)", "", "5 km", "23:40", "4:44", "", "T5", "4:45"],
                ["", "", "", "10 km", "49:30", "4:57", "", "T10", "4:58"],
                ["", "", "", "Půlmaraton", "1:49:30", "5:11", "", "Thalf", "5:15-5:20"],
                ["", "", "", "", "", "", "", "Tmar", "5:40"],
                ["", "", "Cíle spolupráce", "Půlmaraton pod 1:45"],
            ]},
            {"range": "Poznámky!A1:C10", "values": [
                ["Typ", "Datum", "Poznámka"],
                ["Služební cesta", f"{trip.day}.{trip.month}.{trip.year} - {(trip + timedelta(days=2)).day}.{(trip + timedelta(days=2)).month}.{trip.year}", ""],
            ]},
            {"range": "Platby!A1:I10", "values": [
                ["Rok", "Měsíc", "Měsíční plán", "Osobní trénink", "cena", "počet", "VÝŽIVA", "Celkem", "Placeno"], *pay]},
        ],
    }


if __name__ == "__main__":
    print(json.dumps(sheet(date.today()), ensure_ascii=False, indent=1))
