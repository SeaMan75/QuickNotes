$ErrorActionPreference = "Stop"

$RepoUrl = "https://github.com/SeaMan75/QuickNotes.git"
$BranchName = "main"

Write-Host "Инициализация Git-репозитория в текущей папке: $(Get-Location)" -ForegroundColor Cyan

if (-not (Test-Path ".gitignore")) {
    Write-Host "Создание стандартного .gitignore для Rust..." -ForegroundColor Yellow
    @"
/target
**/*.rs.bk
*.pdb
*.db
*.sqlite
*.sqlite3
"@ | Set-Content -Path ".gitignore" -Encoding UTF8
}

if (-not (Test-Path ".git")) {
    git init
} else {
    Write-Host "Папка .git уже существует, пропускаю git init." -ForegroundColor Yellow
}

git branch -M $BranchName

Write-Host "Добавление файлов в индекс..." -ForegroundColor Cyan
git add .

$status = git status --porcelain
if ([string]::IsNullOrWhiteSpace($status)) {
    Write-Host "Нет новых изменений для коммита." -ForegroundColor Yellow
} else {
    git commit -m "Initial commit"
}

$remotes = git remote
if ($remotes -contains "origin") {
    git remote set-url origin $RepoUrl
} else {
    git remote add origin $RepoUrl
}

Write-Host "Отправка файлов в $RepoUrl ($BranchName)..." -ForegroundColor Cyan
git push -u origin $BranchName

Write-Host "Готово! Проект успешно загружен на GitHub." -ForegroundColor Green
