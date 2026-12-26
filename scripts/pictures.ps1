# Copies the pictures taken by the `pictures` test into docs/images, without the title bar of a test copy.
param([string]$From = (Join-Path (Split-Path $PSScriptRoot) 'target/tmp/pictures'))

Add-Type -AssemblyName System.Drawing
$to = Join-Path (Split-Path $PSScriptRoot) 'docs/images'
New-Item -ItemType Directory -Force $to | Out-Null
foreach ($name in 'home', 'bird', 'lounge', 'chat', 'day', 'watching', 'sound', 'away', 'menu', 'role', 'files', 'go-live', 'views', 'private', 'right-click', 'keys', 'ease', 'simple') {
    $file = Get-ChildItem $From -Filter "*-$name.png" -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $file) { Write-Error "There is no picture '$name' in $From. Run the test first."; exit 1 }
    $picture = [System.Drawing.Bitmap]::FromFile($file.FullName)
    # The window is 1280 wide. In Simple it has a title bar, 34 high, which says that it is a test copy.
    $bar = if ($name -eq 'simple') { [int](34 * $picture.Width / 1280) } else { 0 }
    $area = New-Object System.Drawing.Rectangle 0, $bar, $picture.Width, ($picture.Height - $bar)
    $cut = $picture.Clone($area, $picture.PixelFormat)
    $cut.Save((Join-Path $to "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $cut.Dispose()
    $picture.Dispose()
    Write-Host "docs/images/$name.png"
}
