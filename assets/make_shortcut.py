"""產生 Siri 捷徑（未簽章）：python assets/make_shortcut.py 輸出檔 [zh-TW|en]

內容是通用的，不含任何網址、密鑰或個人資料。

iPhone 只接受有 Apple 簽章的捷徑，內容有改才需要重簽。zh-TW 簽章後存成 assets/siri.shortcut，
文字與檔名沿用改名前的，已經加入捷徑的人才不必重做。en 還沒簽章；簽好後在 src/remote.rs 的 shortcut() 加一行。
"""
import plistlib
import sys
import uuid

LANG = sys.argv[2] if len(sys.argv) > 2 else "zh-TW"
# FILE 存在 iPhone 的「捷徑」資料夾，內容是這台電腦的控制網址。
FILE, LINKED, ASK, UNLINKED = {
    "zh-TW": ("tingbo.txt", "已連接。", "要做什麼？", "先在聽播的手機頁按「連接這台電腦」"),
    "en": ("encorecast.txt", "Connected. ", "What should I do?", "First tap “Connect this computer” on the EncoreCast phone page"),
}[LANG]
MARK = "\ufffc"


def uid(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, "tingbo/" + name)).upper()


def out(name):
    return {"Type": "ActionOutput", "OutputName": name, "OutputUUID": uid(name)}


INPUT = {"Type": "ExtensionInput"}


def attach(v):
    return {"Value": v, "WFSerializationType": "WFTextTokenAttachment"}


def text(*parts):
    s, at = "", {}
    for p in parts:
        if isinstance(p, dict):
            at["{%d, 1}" % len(s)] = p
            s += MARK
        else:
            s += p
    return {"Value": {"string": s, "attachmentsByRange": at}, "WFSerializationType": "WFTextTokenString"}


def act(kind, name=None, **p):
    if name:
        p["UUID"] = uid(name)
    return {"WFWorkflowActionIdentifier": "is.workflow.actions." + kind, "WFWorkflowActionParameters": p}


def when(group, value):
    return act("conditional", GroupingIdentifier=uid(group), WFControlFlowMode=0, WFCondition=100,
               WFInput={"Type": "Variable", "Variable": attach(value)})


def step(group, mode):
    return act("conditional", GroupingIdentifier=uid(group), WFControlFlowMode=mode)


ACTIONS = [
    when("setup", INPUT),
    # 手機頁按「連接這台電腦」時帶入網址，先確認連得到再記住。
    act("downloadurl", "check", WFURL=text(INPUT, "status"), WFHTTPMethod="GET"),
    act("gettext", "address", WFTextActionText=text(INPUT)),
    act("documentpicker.save", WFInput=attach(out("address")), WFAskWhereToSave=False,
        WFFileDestinationPath=FILE, WFSaveFileOverwrite=True),
    act("showresult", Text=text(LINKED, out("check"))),
    step("setup", 1),
    act("documentpicker.open", "saved", WFGetFilePath=FILE, WFFileErrorIfNotFound=False),
    when("ready", out("saved")),
    act("ask", "words", WFAskActionPrompt=ASK, WFInputType="Text", WFAllowsMultilineText=False),
    act("urlencode", "encoded", WFInput=text(out("words")), WFEncodeMode="Encode"),
    act("downloadurl", "reply", WFURL=text(out("saved"), "say/", out("encoded")), WFHTTPMethod="GET"),
    act("showresult", Text=text(out("reply"))),
    step("ready", 1),
    act("showresult", Text=UNLINKED),
    step("ready", 2),
    step("setup", 2),
]

WORKFLOW = {
    "WFWorkflowMinimumClientVersion": 900,
    "WFWorkflowMinimumClientVersionString": "900",
    "WFWorkflowClientVersion": "2605.0.5",
    "WFWorkflowIcon": {"WFWorkflowIconStartColor": 463140863, "WFWorkflowIconGlyphNumber": 59446},
    "WFWorkflowImportQuestions": [],
    "WFWorkflowTypes": [],
    "WFWorkflowInputContentItemClasses": ["WFStringContentItem", "WFURLContentItem"],
    "WFWorkflowActions": ACTIONS,
}

if __name__ == "__main__":
    with open(sys.argv[1], "wb") as f:
        plistlib.dump(WORKFLOW, f, fmt=plistlib.FMT_BINARY)
