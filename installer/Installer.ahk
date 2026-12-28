#Requires AutoHotkey v2.0
#SingleInstance Force

;@Ahk2Exe-SetName Multi Clicker Setup
;@Ahk2Exe-SetDescription Multi Clicker Setup Installer
;@Ahk2Exe-SetVersion 1.0.1.0
;@Ahk2Exe-SetProductVersion 1.0.1.0
;@Ahk2Exe-SetCompanyName Silentia Labs
;@Ahk2Exe-SetCopyright Copyright © 2026 Silentia Labs
;@Ahk2Exe-SetOrigFilename MultiClicker-Setup-v1.0.1.exe

#Include "..\lib\WebView2.ahk"
#Include "..\src\Json.ahk"

global APP_VER := "1.0.1"
global tempRoot := A_Temp "\MultiClickerSetup_" A_TickCount
DirCreate(tempRoot)

if (A_IsCompiled) {
    FileInstall("installer.html", tempRoot "\installer.html", 1)
    FileInstall("..\assets\logo.png", tempRoot "\logo.png", 1)
    FileInstall("..\assets\logo.ico", tempRoot "\logo.ico", 1)
} else {
    FileCopy(A_ScriptDir "\installer.html", tempRoot "\installer.html", 1)
    FileCopy(A_ScriptDir "\..\assets\logo.png", tempRoot "\logo.png", 1)
    FileCopy(A_ScriptDir "\..\assets\logo.ico", tempRoot "\logo.ico", 1)
}

if FileExist(tempRoot "\logo.ico")
    TraySetIcon(tempRoot "\logo.ico")

global defaultInstallDir := EnvGet("LOCALAPPDATA") "\Programs\Multi Clicker"
global installDir := defaultInstallDir
global isInstalled := false
global installedVer := ""
global isAutoUpdate := false

ParseInstallerArgs()
DetectExistingInstall()

ParseInstallerArgs() {
    global isAutoUpdate, installDir, isInstalled
    for arg in A_Args {
        if (arg = "/autoupdate") {
            isAutoUpdate := true
        } else if (SubStr(arg, 1, 5) = "/dir=") {
            customDir := Trim(SubStr(arg, 6), '"')
            if (customDir != "") {
                installDir := RTrim(customDir, "\")
                isInstalled := true
            }
        }
    }
}

DetectExistingInstall() {
    global defaultInstallDir, installDir, isInstalled, installedVer
    regKey := "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\MultiClicker"
    regLoc := ""
    regVer := ""
    try regLoc := RegRead(regKey, "InstallLocation")
    try regVer := RegRead(regKey, "DisplayVersion")
    if (regLoc != "" && FileExist(RTrim(regLoc, "\") "\MultiClicker.exe")) {
        if !isInstalled
            installDir := RTrim(regLoc, "\")
        isInstalled := true
        installedVer := regVer
    } else if FileExist(defaultInstallDir "\MultiClicker.exe") {
        if !isInstalled
            installDir := defaultInstallDir
        isInstalled := true
        installedVer := regVer
    }
}
global app := Gui("-Caption -Border", "Multi Clicker Setup")
app.BackColor := "09090b"
app.OnEvent("Close", (*) => CleanupAndExit())
app.OnEvent("Size", (g, minMax, w, h) => (minMax != -1 && IsSet(wv) ? wv.FitToGui() : 0))

DllCall("dwmapi\DwmSetWindowAttribute", "Ptr", app.Hwnd, "Int", 20, "Int*", 1, "Int", 4)
DllCall("dwmapi\DwmSetWindowAttribute", "Ptr", app.Hwnd, "Int", 33, "Int*", 2, "Int", 4)

global wv := WebView2Host(app, tempRoot "\wv2", OnReady, OnMsg)
wv.Navigate("file:///" StrReplace(tempRoot "\installer.html", "\", "/"))
OnExit((*) => CleanupTemp())
app.Show("w640 h440")

OnReady() {
    global installDir, APP_VER, isInstalled, installedVer, isAutoUpdate
    wv.PostJson(Json.Stringify(Map(
        "type", "init",
        "defaultDir", installDir,
        "appVer", APP_VER,
        "isInstalled", isInstalled ? 1 : 0,
        "installedVer", installedVer,
        "isAutoUpdate", isAutoUpdate ? 1 : 0
    )))
    if (isAutoUpdate) {
        SetTimer(() => RunInstall(installDir, -1, -1, true), -250)
    }
}

OnMsg(jsonStr) {
    global installDir
    msg := Json.Parse(jsonStr)
    if !(msg is Map) || !msg.Has("action")
        return

    switch msg["action"] {
        case "ready":
            OnReady()
        case "drag":
            DllCall("ReleaseCapture")
            PostMessage(0x0112, 0xF012, 0, app.Hwnd)
        case "min":
            app.Minimize()
        case "close":
            CleanupAndExit()
        case "browse":
            app.Opt("+OwnDialogs")
            picked := DirSelect("*" installDir, 3, "Pilih Folder Instalasi Multi Clicker")
            if (picked != "") {
                if !InStr(picked, "Multi Clicker")
                    picked := RTrim(picked, "\") "\Multi Clicker"
                installDir := picked
                wv.PostJson(Json.Stringify(Map("type", "dir", "dir", installDir)))
            }
        case "install":
            installDir := msg.Has("dir") ? msg["dir"] : installDir
            doDesktop := msg.Has("desktop") ? Integer(msg["desktop"]) : -1
            doAutostart := msg.Has("autostart") ? Integer(msg["autostart"]) : -1
            RunInstall(installDir, doDesktop, doAutostart, false)
        case "finish":
            doLaunch := msg.Has("launch") ? Integer(msg["launch"]) : 0
            if (doLaunch && FileExist(installDir "\MultiClicker.exe"))
                try Run('"' installDir '\MultiClicker.exe"', installDir)
            CleanupAndExit()
    }
}

SendProg(pct, label, log) {
    wv.PostJson(Json.Stringify(Map("type", "progress", "pct", pct, "label", label, "log", log)))
    Sleep(180)
}

RunInstall(targetDir, doDesktop, doAutostart, autoLaunch := false) {
    global APP_VER, tempRoot
    try {
        SendProg(15, "Menutup proses lama jika berjalan...", "▸ Menunggu MultiClicker.exe berhenti...")
        Loop 15 {
            if ProcessExist("MultiClicker.exe") {
                try ProcessClose("MultiClicker.exe")
                Sleep(250)
            } else {
                break
            }
        }

        SendProg(35, "Menyiapkan folder instalasi...", "✓ Membuat folder " targetDir)
        DirCreate(targetDir)

        SendProg(60, "Memasang MultiClicker.exe & dokumen...", "▸ Mengekstrak MultiClicker.exe & uninstall.exe...")
        if (A_IsCompiled) {
            FileInstall("..\dist\MultiClicker.exe", targetDir "\MultiClicker.exe", 1)
            FileInstall("..\_build\uninstall.exe", targetDir "\uninstall.exe", 1)
            FileInstall("..\BACA-SAYA.txt", targetDir "\BACA-SAYA.txt", 1)
            FileInstall("..\license.txt", targetDir "\license.txt", 1)
        } else {
            FileCopy(A_ScriptDir "\..\dist\MultiClicker.exe", targetDir "\MultiClicker.exe", 1)
            FileCopy(A_ScriptDir "\..\_build\uninstall.exe", targetDir "\uninstall.exe", 1)
            FileCopy(A_ScriptDir "\..\BACA-SAYA.txt", targetDir "\BACA-SAYA.txt", 1)
            FileCopy(A_ScriptDir "\..\license.txt", targetDir "\license.txt", 1)
        }

        shortcutMsg := "✓ Memperbarui shortcut Start Menu"
        if (doDesktop = 1)
            shortcutMsg .= " & Desktop"
        else if (doDesktop = -1)
            shortcutMsg .= " (opsi lama dipertahankan)"
        SendProg(80, "Membuat shortcut...", shortcutMsg)
        exePath := targetDir "\MultiClicker.exe"
        uninstPath := targetDir "\uninstall.exe"

        startMenuDir := A_Programs "\Multi Clicker"
        DirCreate(startMenuDir)
        FileCreateShortcut(exePath, startMenuDir "\Multi Clicker.lnk", targetDir, "", "Multi Clicker", exePath)
        FileCreateShortcut(uninstPath, startMenuDir "\Uninstall Multi Clicker.lnk", targetDir, "", "Uninstall Multi Clicker", uninstPath)

        if (doDesktop = 1)
            FileCreateShortcut(exePath, A_Desktop "\Multi Clicker.lnk", targetDir, "", "Multi Clicker", exePath)

        if (doAutostart = 1)
            FileCreateShortcut(exePath, A_Startup "\Multi Clicker.lnk", targetDir, "--tray", "Multi Clicker", exePath)

        SendProg(95, "Mendaftarkan Uninstaller Windows...", "▸ Mendaftarkan ke Windows Settings → Apps...")
        regKey := "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\MultiClicker"
        RegWrite("Multi Clicker", "REG_SZ", regKey, "DisplayName")
        RegWrite(APP_VER, "REG_SZ", regKey, "DisplayVersion")
        RegWrite("Silentia Labs", "REG_SZ", regKey, "Publisher")
        RegWrite(targetDir, "REG_SZ", regKey, "InstallLocation")
        RegWrite(exePath, "REG_SZ", regKey, "DisplayIcon")
        RegWrite('"' uninstPath '"', "REG_SZ", regKey, "UninstallString")
        RegWrite(1, "REG_DWORD", regKey, "NoModify")
        RegWrite(1, "REG_DWORD", regKey, "NoRepair")

        SendProg(100, "Selesai!", "✓ Multi Clicker v" APP_VER " berhasil dipasang!")
        if (autoLaunch) {
            if FileExist(exePath)
                try Run('"' exePath '"', targetDir)
            if (A_IsCompiled && InStr(A_ScriptFullPath, A_Temp) = 1)
                try Run('cmd.exe /c ping 127.0.0.1 -n 3 > nul & del /f /q "' A_ScriptFullPath '"', , "Hide")
            Sleep(350)
            CleanupAndExit()
            return
        }
        wv.PostJson(Json.Stringify(Map("type", "done")))
    } catch as e {
        wv.PostJson(Json.Stringify(Map("type", "error", "message", "Instalasi gagal: " e.Message)))
    }
}

CleanupTemp() {
    global tempRoot
    if IsSet(wv)
        try wv.Close()
    if DirExist(tempRoot)
        try DirDelete(tempRoot, true)
}

CleanupAndExit() {
    CleanupTemp()
    ExitApp()
}

