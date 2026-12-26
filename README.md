<h1 align="center">Orchard</h1>

<p align="center">
  Finder, Dock и строка меню в стиле macOS для Windows 10 и 11<br>
  <strong>Windows x64</strong> · Rust · Русский и английский · MIT
</p>

<p align="center">
  <strong><a href="https://github.com/Makintosh365/Win-MacRust/releases/latest/download/Orchard-windows-x64.zip">Скачать для Windows x64</a></strong> ·
  <a href="https://github.com/Makintosh365/Win-MacRust/releases/latest">Релиз и SHA-256</a> ·
  <a href="docs/gallery.md">Скриншоты</a> ·
  <a href="docs/guide.md">Руководство</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/computer-dark.png">
  <img src="docs/screenshot.png" width="100%" alt="Orchard в Windows. В Finder открыта страница «Мой компьютер» с шестью дисками, сверху видна строка меню со знаком M, снизу Dock.">
</picture>

В Orchard можно запустить только **Finder** и оставить привычный рабочий стол Windows. Если нужен весь интерфейс, включите **Dock**, строку меню, поиск Spotlight и управление окнами одним запуском `orchard.exe`.

## Установка

1. Скачайте **[Orchard-windows-x64.zip](https://github.com/Makintosh365/Win-MacRust/releases/latest/download/Orchard-windows-x64.zip)**. В разделе Releases выбирайте этот файл. В архивах *Source code* лежат исходники.
2. Нажмите **«Извлечь всё»**. Выберите постоянную папку, например `%USERPROFILE%\Apps\Orchard`. Оставьте файлы запуска рядом с `orchard.exe`.
3. Откройте один из файлов в распакованной папке. Права администратора и установленный Rust не требуются.

| Что хочется сделать | Какой файл открыть | Что произойдёт |
| --- | --- | --- |
| Попробовать Finder | `Orchard-Finder.cmd` | Откроется «Мой компьютер». Автозапуск останется без изменений. |
| Открывать папки в Finder | `Orchard-Finder-Enable.cmd` | Рядом с часами появится M. **Win + E** откроет диски. Finder будет запускаться при входе в вашу учётную запись. |
| Запустить весь рабочий стол | `orchard.exe` | Появятся Dock и строка меню. Orchard временно скроет панель задач Windows и подключит свои сочетания клавиш. |

Сборка без цифровой подписи. [Как сверить SHA-256](docs/guide.md#проверка-архива). Чтобы сначала посмотреть интерфейс без запуска программы, откройте в браузере `Orchard-preview.html` из архива. Внутри 13 сцен в двух темах с демонстрационными данными. В самом Finder операции с файлами настоящие.

### Как вернуть обычное поведение Windows

- **Фоновый Finder** можно остановить до следующего входа через правый щелчок по M рядом с часами. Для отключения автозапуска запустите `Orchard-Finder-Disable.cmd`.
- **Весь рабочий стол** закрывается через **M → Завершить Orchard** в левом верхнем углу. Если вы включили оба режима, выключите каждый отдельно.

Фоновый Finder принимает новые окна локальных папок. При прямом запуске Проводника его окно иногда появляется на мгновение. Уже открытые вкладки, системные диалоги «Открыть» и «Сохранить», сетевые папки и специальные разделы Windows остаются в Проводнике.

## Что попробовать

| В Finder | На всём рабочем столе Orchard |
| --- | --- |
| **Ctrl + Alt + C** открывает все диски с буквами, объёмом и свободным местом. При заполнении от 90 % шкала становится красной. | **Alt + Пробел** открывает Spotlight для поиска приложений, файлов и настроек. |
| **F11**, зелёная кнопка или двойной щелчок по заголовку занимают весь монитор. **Esc** возвращает прежний размер. | **Win + F3** показывает открытые окна и виртуальные рабочие столы в Mission Control. |
| **Ctrl + 4** включает галерею. **Пробел** показывает выбранный файл. | Через меню разделителя Dock можно включить автоскрытие, изменить положение панели и показать миниатюры свёрнутых окон. |

## Скриншоты

| Галерея Finder | Цветные метки |
| :---: | :---: |
| [![Просмотр изображений в Finder](docs/desktop-light.png)](docs/desktop-light.png) | [![Меню цветных меток в тёмной теме](docs/tags.png)](docs/tags.png) |
| **Spotlight** | **Пункт управления** |
| [![Приложения в поиске Spotlight](docs/spotlight.png)](docs/spotlight.png) | [![Редактирование Пункта управления](docs/control-center.png)](docs/control-center.png) |

[Все примеры и пояснения](docs/gallery.md) · [Полный экран](docs/finder-fullscreen.png) · [Тёмная тема](docs/computer-dark.png) · [Горячие клавиши и настройки](docs/guide.md#finder)

## Сборка из исходников

Нужны Rust с поддержкой редакции 2024, MSVC и Windows SDK. В PowerShell выполните

```powershell
git clone https://github.com/Makintosh365/Win-MacRust.git
Set-Location Win-MacRust
cargo build --release --locked --bin orchard
Copy-Item -Path .\packaging\Orchard-Finder*.cmd -Destination .\target\release\
```

Программа появится в `target\release\orchard.exe`. В [руководстве](docs/guide.md#сборка-и-тесты) описаны тесты, статическая компоновка и сборка галереи.

## Лицензия

Код распространяется по [MIT](LICENSE). Шрифт Inter поставляется по [SIL Open Font License](assets/fonts/OFL.txt). [Лицензии сторонних библиотек](THIRD-PARTY-NOTICES.txt). Orchard — независимый проект, не связанный с Apple или Microsoft.
