"""Falešný Garmin most s vymyšlenými daty, jen pro lokální test Rust jádra.

Napodobuje services/garmin-bridge/server.py: Bearer klíč a odpovědi zabalené do {"data": …}.
"""
import math
import os
import random
from datetime import date, datetime, timedelta
from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse

app = FastAPI()
random.seed(1)


@app.middleware("http")
async def wrap(request: Request, call_next):
    if request.url.path.startswith("/llm/"):
        return await call_next(request)
    if not request.headers.get("authorization", "").startswith("Bearer "):
        return JSONResponse({"error": "UNAUTHORIZED"}, status_code=401)
    resp = await call_next(request)
    if resp.status_code != 200:
        return resp
    body = b"".join([c async for c in resp.body_iterator])
    import json
    return JSONResponse({"data": json.loads(body)})


# MOCK_DEMO=1: ukázková data pro snímky obrazovky (#204): týdenní rytmus, realistické názvy, kolo a posilování.
# Bez něj názvy se znaky <, > a & (hlídají escapování).
DEMO = os.environ.get("MOCK_DEMO") == "1"
# MOCK_LANG=en: anglické názvy ukázkových aktivit a závodů (snímky do anglického README, #221)
EN = os.environ.get("MOCK_LANG") == "en"


def L(cs: str, en: str) -> str:
    return en if EN else cs


DEMO_KIND: dict[int, int] = {}  # id aktivity → druh kol (0 volný běh, 1 intervaly, 3 tempo)
DEMO_WEEK = {  # den v týdnu → (typ, název, km, rychlost m/s, druh kol)
    0: ("running", L("Volný běh", "Easy run"), (8, 10), (2.85, 3.0), 0),
    1: ("cycling", L("Kolo do práce", "Bike commute"), (14, 18), (6.2, 7.0), 0),
    2: ("running", L("Intervaly 6×1 km", "Intervals 6×1 km"), (11, 12), (3.05, 3.2), 1),
    3: ("strength_training", L("Posilování", "Strength"), (0, 0), (0, 0), 0),
    4: ("running", L("Tempový běh", "Tempo run"), (9, 10), (3.1, 3.25), 3),
    6: ("running", L("Dlouhý běh", "Long run"), (14, 20), (2.75, 2.9), 0),
}


def demo_acts(s: date, e: date):
    out, d = [], s
    while d <= e:
        n = (d - date(2025, 1, 1)).days
        rnd = random.Random(n)
        spec = DEMO_WEEK.get(d.weekday())
        # občas volno: rytmus nepůsobí strojově
        if spec and not (d.weekday() == 1 and n % 3 == 0) and not (d.weekday() == 3 and n % 2 == 0):
            typ, name, (k0, k1), (s0, s1), kind = spec
            aid = 9000000 + n
            DEMO_KIND[aid] = kind
            act = {"activityId": aid, "activityName": name, "startTimeLocal": f"{d} {'17:45' if d.weekday() in (1, 3) else '07:10'}:00",
                   "activityType": {"typeKey": typ}, "calories": 300}
            if typ == "strength_training":
                act.update({"duration": 2700.0, "averageHR": rnd.randint(105, 120), "maxHR": 150})
            else:
                km = round(rnd.uniform(k0, k1), 1)
                sp = rnd.uniform(s0, s1)
                run = typ == "running"
                act.update({"distance": km * 1000.0, "duration": km * 1000 / sp, "averageSpeed": sp,
                            "averageHR": rnd.randint(138, 156) if run else rnd.randint(115, 130), "maxHR": rnd.randint(165, 178),
                            "elevationGain": rnd.randint(30, 160), "calories": round(km * (68 if run else 25)),
                            "aerobicTrainingEffect": round(rnd.uniform(2.6, 3.8), 1)})
                if run:
                    act["vO2MaxValue"] = round(49 + n / 150, 1)
                    # sebehodnocení z hodinek (#325): RPE ×10, pocit 0–100; jen u části běhů
                    if n % 2 == 0:
                        act.update({"directWorkoutRpe": rnd.choice([30, 40, 50, 60, 70]), "directWorkoutFeel": rnd.choice([25, 50, 75])})
            out.append(act)
        d += timedelta(days=1)
    return out


@app.get("/activities/by-date")
def acts(start: str, end: str):
    s, e = date.fromisoformat(start), date.fromisoformat(end)
    if DEMO:
        return demo_acts(s, e)
    out, d, i = [], s, 0
    while d <= e:
        if d.weekday() in (0, 2, 4, 6):
            km = random.choice([6, 8, 10, 12, 16])
            sp = random.uniform(2.9, 3.4)
            out.append({"activityId": 9000000 + (d - date(2025, 1, 1)).days, "activityName": f"Test běh <{km}> & co",
                "startTimeLocal": f"{d} 07:30:00", "activityType": {"typeKey": "running"},
                "distance": km * 1000.0, "duration": km * 1000 / sp, "averageHR": random.randint(135, 158),
                "maxHR": 175, "elevationGain": random.randint(20, 120), "calories": km * 70,
                "averageSpeed": sp, "aerobicTrainingEffect": 3.1,
                "vO2MaxValue": round(48 + (d - date(2025, 1, 1)).days / 120, 1)})
        d += timedelta(days=1)
    return out

@app.get("/race-predictions")
def race_predictions():
    # vymyšlené predikce, mírně se zlepšují s časem
    k = 1 - (date.today() - date(2025, 1, 1)).days / 20000
    return {"userId": 1, "calendarDate": str(date.today()), "time5K": round(1500 * k),
            "time10K": round(3120 * k), "timeHalfMarathon": round(6900 * k), "timeMarathon": round(14600 * k)}


@app.get("/profile")
def profile():
    # vymyšlený profil (tvar jako userprofile-service/userprofile/user-settings), váha v gramech
    return {"id": 1, "userData": {"gender": "MALE", "birthDate": "1985-04-12", "height": 180.0, "weight": 74500.0,
            "vo2MaxRunning": 52.0, "lactateThresholdHeartRate": 165, "lactateThresholdSpeed": 0.3846,
            "measurementSystem": "metric"}}


@app.get("/hr-zones")
def hr_zones():
    # vymyšlené nastavení zón v Garmin Connect (tvar jako biometric-service/heartRateZones)
    base = {"trainingMethod": "LACTATE_THRESHOLD", "maxHeartRateUsed": 185, "restingHeartRateUsed": 50,
            "lactateThresholdHeartRateUsed": 165}
    return [{**base, "sport": "DEFAULT", "zone1Floor": 105, "zone2Floor": 125, "zone3Floor": 140, "zone4Floor": 152, "zone5Floor": 162},
            {**base, "sport": "RUNNING", "zone1Floor": 110, "zone2Floor": 130, "zone3Floor": 145, "zone4Floor": 155, "zone5Floor": 165}]


# tréninky zapsané přes POST /workouts a naplánované přes /schedule (jen v paměti)
WORKOUTS: dict[int, dict] = {}
SCHEDULED: list[dict] = []


@app.get("/calendar")
def calendar(start: str, end: str):
    # vymyšlené tréninky v kalendáři Garminu: každý druhý den od zítřka, týden dopředu
    names = [L("Rozklus 8 km", "Warm-up 8 km"), L("Intervaly 6×800 m", "Intervals 6×800 m"), "Tempo 5 km", L("Dlouhý běh 16 km", "Long run 16 km")]
    today = date.today()
    fake = [{"workoutScheduleId": 9000 + i, "workoutId": 800 + i, "date": str(today + timedelta(days=1 + 2 * i)),
             "workoutName": names[i % len(names)], "sportTypeKey": "running"} for i in range(4)]
    own = [{"workoutScheduleId": s["id"], "calendarDate": s["date"], "date": s["date"], "workoutId": s["workoutId"],
            "workoutName": WORKOUTS[s["workoutId"]].get("workoutName"), "sportTypeKey": "running",
            "workout": {"workoutId": s["workoutId"], "workoutName": WORKOUTS[s["workoutId"]].get("workoutName"),
                        "description": WORKOUTS[s["workoutId"]].get("description")}}
           for s in SCHEDULED if start <= s["date"] <= end]
    return fake + own


@app.get("/events")
def events(start: str, end: str):
    # vymyšlené závody v kalendáři Garminu (tvar podle /calendar-service/events)
    today = date.today()
    out = [
        {"id": 31001, "eventName": L("Jarní půlmaraton", "Spring Half Marathon") if DEMO else "Vymyšlený půlmaraton", "date": str(today + timedelta(days=60)), "eventType": "running",
         "race": True, "location": L("Praha", "Prague"),
         "completionTarget": {"value": 21.0975, "unit": "kilometer", "unitType": "distance"},
         "eventCustomization": {"customGoal": {"value": 6300.0, "unit": "second", "unitType": "time"}, "isPrimaryEvent": True}},
        {"id": 31002, "eventName": L("Zimní desítka", "Winter 10K") if DEMO else "Vymyšlená desítka", "date": str(today + timedelta(days=20)), "eventType": "running",
         "race": True, "completionTarget": {"value": 10000, "unit": "meter", "unitType": "distance"}},
    ]
    return [e for e in out if start <= e["date"] <= end]


@app.get("/devices")
def devices():
    return [{"deviceId": 4242, "productDisplayName": "Vymyšlené hodinky", "primaryActivityTrackerIndicator": True}]


@app.post("/workouts")
async def create_workout(request: Request):
    body = await request.json()
    wid = 7000 + len(WORKOUTS)
    WORKOUTS[wid] = body
    return {"workoutId": wid, "workoutName": body.get("workoutName")}


@app.put("/workouts/{wid}")
async def update_workout(wid: int, request: Request):
    WORKOUTS[wid] = await request.json()
    return {}


@app.post("/workouts/{wid}/schedule")
async def schedule_workout(wid: int, request: Request):
    body = await request.json()
    sid = 8000 + len(SCHEDULED)
    SCHEDULED.append({"id": sid, "workoutId": wid, "date": body["date"]})
    return {"workoutScheduleId": sid}


@app.put("/calendar/{sid}")
async def reschedule(sid: int, request: Request):
    body = await request.json()
    for s in SCHEDULED:
        if s["id"] == sid:
            s["date"] = body["date"]
    return {}


@app.post("/workouts/{wid}/push")
def push_workout(wid: int):
    return {}
@app.get("/wellness/hrv")
def hrv(day: str): return {"hrvSummary": {"calendarDate": day, "lastNightAvg": random.randint(58, 68) if DEMO else random.randint(45, 75), "status": "BALANCED"}}
@app.get("/wellness/rhr")
def rhr(day: str): return {"allMetrics": {"metricsMap": {"WELLNESS_RESTING_HEART_RATE": [{"calendarDate": day, "value": random.randint(46, 54)}]}}}
@app.get("/wellness/sleep")
def sleep(day: str):
    total = random.randint(22000, 30000)
    deep, rem, awake = int(total * random.uniform(0.15, 0.22)), int(total * random.uniform(0.18, 0.25)), random.randint(600, 2400)
    return {"dailySleepDTO": {"sleepTimeSeconds": total, "sleepScores": {"overall": {"value": random.randint(60, 90)}},
            "deepSleepSeconds": deep, "remSleepSeconds": rem, "lightSleepSeconds": total - deep - rem, "awakeSleepSeconds": awake,
            "averageRespirationValue": round(random.uniform(12.5, 15.5), 1), "averageSpO2Value": round(random.uniform(93, 97), 1),
            "avgSleepStress": round(random.uniform(10, 25), 1)}}
@app.get("/wellness/summary")
def summary(day: str):
    # kalorie a doba měření stresu (#341); občas den bez hodinek přes noc (kratší nošení)
    bmr, active = 1850, random.randint(450, 1400)
    worn = random.choice([86400, 86400, 86400, 54000])
    rest, act = int(worn * 0.45), random.randint(1800, 6000)
    return {"calendarDate": day, "totalSteps": random.randint(6000, 16000), "averageStressLevel": random.randint(22, 40),
            "highStressDuration": random.randint(0, 3600), "moderateIntensityMinutes": random.randint(0, 40),
            "vigorousIntensityMinutes": random.randint(0, 60),
            "totalKilocalories": bmr + active, "activeKilocalories": active, "bmrKilocalories": bmr,
            "restStressDuration": rest, "lowStressDuration": int(worn * 0.3), "activityStressDuration": act,
            "uncategorizedStressDuration": max(0, worn - rest - int(worn * 0.3) - act)}
@app.get("/wellness/training-status")
def training_status(day: str):
    acute, chronic = random.randint(350, 650), random.randint(400, 600)
    return {"mostRecentVO2Max": {"generic": {"calendarDate": day, "vo2MaxPreciseValue": round(random.uniform(50.5, 52.5), 1)}},
            "mostRecentTrainingStatus": {"latestTrainingStatusData": {"4242": {
                "calendarDate": day, "trainingStatus": 7, "trainingStatusFeedbackPhrase": "PRODUCTIVE_1", "primaryTrainingDevice": True,
                "acuteTrainingLoadDTO": {"dailyTrainingLoadAcute": acute, "dailyTrainingLoadChronic": chronic,
                                          "dailyAcuteChronicWorkloadRatio": round(acute / chronic, 1)}}}},
            "mostRecentTrainingLoadBalance": {"metricsTrainingLoadBalanceDTOMap": {"4242": {
                "calendarDate": day, "primaryTrainingDevice": True, "trainingBalanceFeedbackPhrase": "BALANCED",
                "monthlyLoadAerobicLow": random.randint(500, 900), "monthlyLoadAerobicHigh": random.randint(400, 800),
                "monthlyLoadAnaerobic": random.randint(50, 250),
                "monthlyLoadAerobicLowTargetMin": 600, "monthlyLoadAerobicLowTargetMax": 1000,
                "monthlyLoadAerobicHighTargetMin": 450, "monthlyLoadAerobicHighTargetMax": 800,
                "monthlyLoadAnaerobicTargetMin": 100, "monthlyLoadAnaerobicTargetMax": 300}}}}
@app.get("/wellness/endurance-score")
def endurance_score(day: str):
    # pomalu rostoucí skóre podle dne v roce, ať graf ukazuje trend
    base = 6200 + date.fromisoformat(day).timetuple().tm_yday * 2
    return {"calendarDate": day, "overallScore": base + random.randint(-30, 30), "classification": 3, "feedbackPhrase": 22}
@app.get("/wellness/hill-score")
def hill_score(day: str):
    return {"calendarDate": day, "overallScore": random.randint(58, 62), "strengthScore": random.randint(45, 55),
            "enduranceScore": random.randint(60, 70), "hillScoreClassificationId": 3}
@app.get("/weigh-ins")
def weigh_ins(start: str, end: str):
    # ráno skoro každý den, hmotnost v gramech; pomalu klesá
    s, e = date.fromisoformat(start), date.fromisoformat(end)
    out, d = [], s
    while d <= e:
        if random.random() < 0.7:
            ms = int(datetime(d.year, d.month, d.day, 6, random.randint(30, 59)).timestamp() * 1000)
            g = round((76.5 - (d - date(2026, 1, 1)).days * 0.004 + random.uniform(-0.4, 0.4)) * 1000)
            m = {"samplePk": ms, "date": ms, "calendarDate": d.isoformat(), "weight": g, "sourceType": "INDEX_SCALE", "timestampGMT": ms - 3600000}
            out.append({"summaryDate": d.isoformat(), "numOfWeightEntries": 1, "latestWeight": m, "allWeightMetrics": [m]})
        d += timedelta(days=1)
    return {"dailyWeightSummaries": out[::-1], "totalAverage": {}}
@app.get("/wellness/readiness")
def ready(day: str):
    # Garmin vrací víc záznamů za den; Peaka bere ranní (AFTER_WAKEUP_RESET)
    return [{"calendarDate": day, "timestamp": f"{day}T14:00:00.0", "score": random.randint(30, 95),
             "level": "MODERATE", "inputContext": "UPDATE_REALTIME_VARIABLES"},
            {"calendarDate": day, "timestamp": f"{day}T05:45:00.0", "score": random.randint(30, 95),
             "level": "HIGH", "inputContext": "AFTER_WAKEUP_RESET"}]
@app.get("/wellness/body-battery")
def bb(start: str, end: str | None = None):
    return [{"date": start, "bodyBatteryValuesArray": [[1, random.randint(5, 25)], [2, random.randint(70, 100)]],
             "bodyBatteryValueDescriptorDTOList": [
                 {"bodyBatteryValueDescriptorIndex": 0, "bodyBatteryValueDescriptorKey": "timestamp"},
                 {"bodyBatteryValueDescriptorIndex": 1, "bodyBatteryValueDescriptorKey": "bodyBatteryLevel"}]}]


@app.get("/running-tolerance")
def running_tolerance(start: str, end: str):
    d0 = date.fromisoformat(start)
    days = (date.fromisoformat(end) - d0).days + 1
    return [{"calendarDate": (d0 + timedelta(days=i)).isoformat(), "acuteImpactLoad": random.randint(300, 900),
             "acuteDistance": random.randint(20000, 60000), "acuteTolerance": 800} for i in range(days)]


@app.get("/activities/{aid}/splits")
def splits(aid: int):
    rnd = random.Random(aid)
    kind = DEMO_KIND.get(aid, 0) if DEMO else aid % 3
    if kind == 3 or (not DEMO and kind == 0 and aid % 2):  # tempový běh podle tréninku: rozklus, jeden úsek, výklus
        return {"lapDTOs": [lap(rnd, 0, 2000.0, rnd.uniform(2.4, 2.6), "WARMUP"), lap(rnd, 1, 6000.0, rnd.uniform(2.95, 3.1), "INTERVAL"),
                            lap(rnd, 2, 1000.0, rnd.uniform(2.3, 2.5), "COOLDOWN")]}
    if kind == 0 and DEMO:  # volný běh v ukázce: rovnoměrná kola po kilometru
        return {"lapDTOs": [lap(rnd, i, 1000.0, rnd.uniform(2.8, 2.92), "ACTIVE") for i in range(rnd.choice([8, 10, 14]))]}
    if kind == 0:  # volný běh: kola po kilometru bez struktury
        return {"lapDTOs": [lap(rnd, i, 1000.0, rnd.uniform(2.9, 3.5), "ACTIVE") for i in range(rnd.choice([6, 8, 10]))]}
    # intervaly 6x1 km s pauzou, před nimi 2 rovinky; u kind 2 bez typu úseku (starší kola, odhad podle tempa)
    laps = [lap(rnd, 0, 2000.0, rnd.uniform(2.4, 2.6), "WARMUP")]
    for _ in range(2):
        laps += [lap(rnd, len(laps), 100.0, rnd.uniform(4.3, 4.7), "INTERVAL"), lap(rnd, len(laps) + 1, 60.0, 1.3, "RECOVERY")]
    for r in range(6):
        laps.append(lap(rnd, len(laps), 1000.0, rnd.uniform(2.9, 3.05), "INTERVAL"))
        if r < 5:
            laps.append(lap(rnd, len(laps), 200.0, rnd.uniform(1.4, 1.8), "RECOVERY"))
    laps.append(lap(rnd, len(laps), 2000.0, rnd.uniform(2.3, 2.5), "COOLDOWN"))
    if kind == 2:
        for x in laps:
            del x["intensityType"]
    return {"lapDTOs": laps}


def lap(rnd, i, dist, sp, intensity):
    fast = intensity == "INTERVAL"
    return {"lapIndex": i + 1, "distance": dist, "duration": dist / sp, "averageSpeed": sp,
            "averageHR": rnd.randint(145, 158) if fast else rnd.randint(118, 140), "maxHR": rnd.randint(158, 172),
            "averageRunCadence": rnd.uniform(160, 172) if fast else rnd.uniform(148, 156),
            "elevationGain": rnd.randint(0, 15), "intensityType": intensity}


@app.get("/activities/{aid}/weather")
def weather(aid: int):
    # počasí u aktivity (#329): Garmin vrací °F a mph; poloha stanice se do Peaky neukládá
    rnd = random.Random(aid)
    temp = rnd.randint(30, 82)
    return {"temp": temp, "apparentTemp": temp - rnd.randint(0, 6), "dewPoint": temp - rnd.randint(4, 20),
            "relativeHumidity": rnd.randint(40, 95), "windDirection": rnd.randint(0, 359), "windSpeed": rnd.randint(0, 18),
            "weatherStationDTO": {"id": "X", "name": "Vymyšlená stanice"}, "latitude": 50.0, "longitude": 14.4,
            "weatherTypeDTO": {"desc": rnd.choice(["Cloudy", "Fair", "Light Rain", "Mostly Cloudy"])}}


@app.get("/activities/{aid}/details")
def details(aid: int):
    rnd = random.Random(aid)
    rows, dist, ele, hr = [], 0.0, 250.0, 110.0
    lat0, lon0 = 50.08 + rnd.uniform(-0.02, 0.02), 14.42 + rnd.uniform(-0.03, 0.03)  # vymyšlený okruh
    sp, cad, slope = 2.9, 168.0, 0.0
    for t in range(0, 3000, 5):
        if DEMO:  # plynulé křivky: tempo a tep se mění pozvolna, tep sleduje tempo se zpožděním
            sp = max(2.5, min(3.4, sp + rnd.uniform(-0.04, 0.04) + (2.95 - sp) * 0.02))
            slope = max(-0.5, min(0.5, slope * 0.97 + rnd.uniform(-0.08, 0.08) + (250 - ele) * 0.0008))
            ele += slope
            hr += (118 + (sp - 2.5) * 45 + min(t, 900) / 900 * 12 - hr) * 0.03 + rnd.uniform(-0.6, 0.6)
            cad += (160 + (sp - 2.5) * 18 - cad) * 0.1 + rnd.uniform(-0.8, 0.8)
        else:
            sp = max(2.0, min(4.2, 3.2 + rnd.uniform(-0.4, 0.4)))
            ele += rnd.uniform(-1.5, 1.5)
            hr = max(100.0, min(185.0, hr + rnd.uniform(-2, 2.6) if t < 2400 else hr + rnd.uniform(-1, 3)))
            cad = rnd.randint(165, 180)
        dist += sp * 5
        a = t / 3000 * 2 * math.pi
        lat, lon = lat0 + 0.012 * math.sin(a), lon0 + 0.02 * (1 - math.cos(a)) + 0.004 * math.sin(3 * a)
        rows.append({"metrics": [float(t), round(hr), round(sp, 2), round(ele, 1), dist, round(cad), lat, lon]})
    return {"metricDescriptors": [{"metricsIndex": 0, "key": "sumDuration"}, {"metricsIndex": 1, "key": "directHeartRate"},
                                  {"metricsIndex": 2, "key": "directSpeed"}, {"metricsIndex": 3, "key": "directElevation"},
                                  {"metricsIndex": 4, "key": "sumDistance"}, {"metricsIndex": 5, "key": "directRunCadence"},
                                  {"metricsIndex": 6, "key": "directLatitude"}, {"metricsIndex": 7, "key": "directLongitude"}],
            "activityDetailMetrics": rows}


# Falešný server modelu kompatibilní s OpenAI pro AI rozbor (#249): adresa http://127.0.0.1:8000/llm/v1, model „mock“.
# Bez klíče (jako lokální Ollama); odpověď staví z poslaného souhrnu, nic se neposílá ven.
@app.get("/llm/v1/models")
def llm_models():
    return {"object": "list", "data": [{"id": "mock", "object": "model"}]}


@app.post("/llm/v1/chat/completions")
async def llm_chat(request: Request):
    import json
    body = await request.json()
    content = body["messages"][1]["content"]
    if "receptura" in json.dumps(body.get("response_format") or {}) or "Dish:" in json.dumps(content)[:20]:
        # návrh receptury (#349) a fotka jídla (#350): smyšlené složení a odhad hodnot surovin na 100 g (#390);
        # s fotkou i otázky na skryté tuky, „svíčková“ v popisu = shoda s katalogem, „pizza“ = suroviny, které databáze nemá
        text = content if isinstance(content, str) else content[0]["text"]
        note = text.split("\n")[0].removeprefix("Dish:").strip()
        photo = isinstance(content, list)
        def n(kcal, p, c, f, fib=0):
            return {"kcal": kcal, "protein": p, "carbs": c, "fat": f, "fiber": fib}
        if "pizza" in note.lower():
            out = {"name": "Pizza s BBQ omáčkou", "catalog": "", "variant": "",
                   "parts": [{"label": "pizza těsto", "query": "testo pizza", "en": "pizza crust", "g": 250, "per100": n(265, 8, 50, 3.5, 2)},
                             {"label": "rajčatový základ", "query": "rajcatova omacka", "en": "tomato sauce", "g": 80, "per100": n(40, 1.5, 7, 0.5, 1.5)},
                             {"label": "BBQ omáčka", "query": "bbq omacka", "en": "barbecue sauce", "g": 40, "per100": n(172, 1, 40, 0.6, 0.5)},
                             {"label": "mozzarella", "query": "mozzarella", "en": "cheese, mozzarella", "g": 120, "per100": n(280, 22, 2, 20.5)},
                             {"label": "uzená slanina", "query": "slanina", "en": "bacon", "g": 50, "per100": n(900, 12, 1, 38)}],
                   "variants": [], "questions": ["Kolik bylo sýra?"] if photo else []}
        elif "svíčková" in note.lower():
            out = {"name": "Svíčková na smetaně", "catalog": "svickova", "variant": "6 knedlíků",
                   "parts": [{"label": "hovězí maso", "query": "maso hovezi", "en": "beef, round", "g": 120},
                             {"label": "houskový knedlík", "query": "knedlik houskovy", "en": "bread, white", "g": 240}],
                   "variants": [], "questions": ["Kolik bylo omáčky?"] if photo else []}
        else:
            out = {"name": "Jídlo z fotky" if note == "(photo only)" else note.capitalize()[:80], "catalog": "", "variant": "",
                   "parts": [{"label": "kuřecí maso", "query": "kureci maso", "en": "chicken, breast, raw", "g": 80},
                             {"label": "nudle", "query": "nudle", "en": "noodles, egg, cooked", "g": 60},
                             {"label": "mrkev", "query": "mrkev", "en": "carrots, raw", "g": 40},
                             {"label": "celer", "query": "celer", "en": "celeriac, raw", "g": 20}]
                            + ([{"label": "olej", "query": "olej", "en": "oil, canola", "g": 10}] if photo else []),
                   "variants": [{"name": "velký talíř", "g": [120, 90, 60, 30] + ([15] if photo else [])}],
                   "questions": ["Bylo maso smažené? Kolik oleje?", "Byla v polévce smetana?"] if photo else []}
        return {"choices": [{"message": {"role": "assistant", "content": json.dumps(out, ensure_ascii=False)}}]}
    if isinstance(content, list):
        # štítek přes AI (#347): fotky přijdou jako image_url; vrátí smyšlený štítek se záměrným rozporem
        # (cukry nad sacharidy), ať je vidět zvýraznění k ruční kontrole
        images = [c for c in content if c.get("type") == "image_url"]
        out = {"name": "Proteinová tyčinka kakao", "brand": "Ukázka", "barcode": None, "package_g": 45, "per": "100g",
               "serving_g": 45, "energy_kj": 1590, "energy_kcal": 380, "protein": 30, "carbs": 35, "sugar": 38 if images else 0,
               "fat": 12, "sat_fat": 6, "fiber": 6, "salt": 0.4, "sodium_g": None}
        return {"choices": [{"message": {"role": "assistant", "content": json.dumps(out, ensure_ascii=False)}}]}
    s = json.loads(content)
    weeks = s.get("weekly") or [{}]
    km = weeks[-2].get("run_km", 0) if len(weeks) > 1 else 0
    rec = s.get("recovery") or {}
    acwr = (s.get("load") or {}).get("acwr")
    nxt = (s.get("plan") or {}).get("next") or []
    risky = acwr is not None and acwr > 1.3
    out = {
        "status": "caution" if risky else "good",
        "headline": "Zátěž roste rychle, hlídej regeneraci." if risky else "Trénink drží rytmus, regenerace v normě.",
        "summary": f"Minulý týden {km} km. HRV za 7 dní {rec.get('hrv_7d')} ms proti {rec.get('hrv_28d')} ms předtím, "
                   f"spánek {rec.get('sleep_h_7d')} h. Poměr zátěže {acwr}.",
        "risks": [{"kind": "overload", "level": "medium", "text": "Poměr zátěže je nad 1,3."}] if risky else [],
        "recommendations": [{"date": nxt[0]["date"], "text": "Drž plán, klidné tempo."}] if nxt else [{"date": None, "text": "Drž plán."}],
    }
    return {"choices": [{"message": {"role": "assistant", "content": json.dumps(out, ensure_ascii=False)}}]}
